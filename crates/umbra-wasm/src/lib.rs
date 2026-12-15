//! The JavaScript boundary.
//!
//! This crate marshals and nothing else: every algorithm lives in the crates it
//! re-exports, where it can be tested natively (ADR 0002).
//!
//! [`Core`] is the state a worker keeps between tasks: the systems it has
//! assembled and the expected-count rates it has evaluated, both keyed by the
//! **content key the client computed**. The client already hashes the task to
//! look it up in its cache, so letting the façade invent a second key would give
//! the same task two identities.
//!
//! [`EXPECTED`] stores λ as a **rate per second**, not as counts at the scene's
//! exposure. Exposure then stays a free parameter of `SIMULATE` — the slider
//! moves without rebuilding the forward model — and the counts at any exposure
//! are `Poisson(rate · t)`.
//!
//! Bulk data must never cross this boundary through serde: `Vec<f32>` and
//! `Vec<u32>` arrive in JavaScript as `Float32Array` and `Uint32Array`, which
//! the worker then *transfers* to the main thread (spec §4.6).

use std::collections::{BTreeMap, HashMap};

use umbra_core::{stream_id, Philox};
use umbra_design::{edge_candidates, survey_hypotheses, utility_with, DesignScene, UtilityRule};
use umbra_forward::{build_system_2d, expected as expected_counts, SceneSpec, System};
use umbra_infer::{Bounds, VoidParams};
use umbra_physics::{event_mc, generate_default, EventConfig, Fidelity, FluxTable, RayBin, Tracks};
use umbra_recon::{
    tv_curvature, A1Config, A2Config, Control, PoissonMap, Problem, ResultCard, Solver, SolverKind,
    Start, TransmissionEm,
};
use umbra_stats::laplace::{LaplaceConfig, PoissonProblem, Uncertainty};
use umbra_stats::posterior::{
    sample as sample_field, FieldPrior, FieldProblem, HmcConfig, SampledSigma,
};
use umbra_stats::{
    alternative as template_alternative, bootstrap_sigma, lee_calibrate_with, scan_with_map,
    sprt as sequential, worst_ratio, Crossing, LeeConfig, ScanConfig, ScanProblem, Step,
    TemplateBank, WaldBoundaries,
};
use umbra_vis::{coverage_rose, local_psf};
use wasm_bindgen::prelude::*;

/// Version of the compute-core API contract.
///
/// The TypeScript client compares this against its own expectation at startup,
/// so a stale cached `.wasm` fails loudly instead of silently mismatching.
pub const API_VERSION: &str = "0.8.0";

/// Task id mixed into a `SIMULATE` stream id.
///
/// Distinct from the exposure simulator's checkpoint (`1`) and thinning (`2`)
/// ids, so a single-exposure simulation never shares a random stream with a
/// scrubbed one: the two would otherwise draw correlated counts from the same
/// Philox blocks and the difference between them would look like signal.
const TASK_SIMULATE: u32 = 3;

/// The largest iteration budget a single `RECON` will run.
///
/// A worker cannot be interrupted from inside a solver step, so an unbounded
/// request would hold a thread and starve the pool. Ten thousand steps is far
/// past any interactive budget and still bounded.
const MAX_RECON_ITERATIONS: u32 = 10_000;

/// The largest bootstrap a single `UNCERTAINTY` will run.
///
/// Each replicate is a full solver run, so the cost is linear in this number and
/// a worker cannot be interrupted mid-task. Two hundred is past what a card can
/// afford interactively and still bounded; the campaign that decides coverage
/// runs thousands in `umbra bootstrap`, not here.
const MAX_BOOTSTRAP_REPLICATES: u32 = 200;

/// The largest chain a single `POSTERIOR` will run.
///
/// A trajectory costs `leapfrogs` forward passes, so the budget is set by
/// mixing rather than by cost; the campaign that decided the row ran 6 000 and
/// the ceiling only stops a malformed request from pinning a worker forever.
const MAX_POSTERIOR_STEPS: u32 = 40_000;

/// The most leapfrogs one trajectory may take.
///
/// Twelve is the campaign's setting; a longer trajectory is a different
/// integrator budget rather than a stronger posterior, and past this a typo is
/// more likely than an experiment.
const MAX_POSTERIOR_LEAPFROGS: u32 = 64;

/// A seed for a counts key, so the same question gets the same replicates.
///
/// Deterministic rather than random: a bootstrap that changed its answer when
/// the page re-ran would look like a second measurement of the same data, and
/// the content key already names everything the draws depend on.
fn seed_from_key(key: &str) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325u64;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash ^ 0xB007_5717
}

/// The largest template bank a single `SCAN` will run.
///
/// Every radius costs a footprint gather per voxel, so the scan's cost is linear
/// in the bank. Eight discs span a cavern from one to eight voxels, which is
/// past the range the default scene can resolve, and a bound keeps a malformed
/// request from turning a worker into a space heater.
const MAX_SCAN_SCALES: usize = 8;

/// The largest toy campaign one browser `LEE_CALIB` will run.
///
/// The page runs it in one worker, with no threads to split it across, and the
/// result has to arrive while the user is still looking at the picture. Two
/// thousand toys on a 32 x 32 grid is already a noticeable wait. The campaign
/// that decides M3 — 10^5 toys on 10^6 voxels — is a bench and a CI job (§10.3),
/// not this: what the browser needs is enough toys to say whether its own peak
/// is ordinary, not enough to pin a rate to a percent.
const MAX_LEE_TOYS: u32 = 2_000;

/// The largest trace a single browser `SPRT` will produce.
///
/// One point per exposure window, and a Timeline draws them: 512 is far more
/// resolution than a page-height figure can show, and a bound keeps a malformed
/// request from splitting a million counts into a million vectors.
const MAX_SPRT_WINDOWS: u32 = 512;

/// Stream id for splitting a stored dataset into exposure windows.
///
/// Its own stream, like the simulator's and the bootstrap's, so a trace never
/// shares Philox blocks with the counts it is reading.
const SPRT_STREAM: u64 = 0x53_50_52_54_00_00_00_02;

/// Seed for that split.
///
/// Fixed rather than random: the trace is a conditional summary of one dataset,
/// so a page that re-rendered it would otherwise draw a different path from the
/// same counts and look like a second measurement.
const SPRT_SEED: u64 = 0x5A_11_C0_DE;

/// The seed every browser calibration uses.
///
/// The bench's own seed, so the page's null is reproducible with
/// `UMBRA_LEE_SEED`. The answer depends on it only through Monte Carlo noise.
const BROWSER_LEE_SEED: u64 = 0x00c0_ffee;

/// A 3 sigma detection's global false-positive rate (§7).
const NOMINAL_3_SIGMA: f64 = 1.35e-3;

/// Spacing of the global-`p` curve: 0 to 6 sigma in steps of 0.05.
const GLOBAL_P_STEP: f32 = 0.05;

/// Entries in that curve, inclusive of both ends.
const GLOBAL_P_STEPS: usize = 121;

/// Returns the API version this build speaks.
#[wasm_bindgen]
pub fn api_version() -> String {
    API_VERSION.to_string()
}

/// Whether the client's expected version matches this build.
#[wasm_bindgen]
pub fn version_matches(expected: &str) -> bool {
    expected == API_VERSION
}

/// Entry point for the number of workers the pool should use.
///
/// Kept native so the same policy is unit-testable: `hardwareConcurrency − 1`,
/// clamped to `[1, 4]`, which is the worker-pool size in spec §4.4.
pub fn worker_count(hardware_concurrency: u32) -> u32 {
    hardware_concurrency.saturating_sub(1).clamp(1, 4)
}

/// A task the core refused, with a stable code for the UI.
///
/// The code is a fixed identifier (`unknown_system`, `scene`, …), not prose, so
/// the client can branch on it without matching on wording. [`Display`] renders
/// it as `code: message`, which is the shape `web/src/compute/handler.ts`
/// parses back apart.
///
/// [`Display`]: std::fmt::Display
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreError {
    /// Stable identifier for the failure.
    pub code: &'static str,
    /// Human-readable detail, shown to the user.
    pub message: String,
}

impl CoreError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// Result of `RECON`, matching `Results.RECON` in the client.
#[derive(Debug, Clone, PartialEq)]
pub struct ReconOutcome {
    /// One entry per voxel, in g cm⁻³.
    pub density: Vec<f32>,
    /// Steps actually taken, which is fewer than requested when the solver
    /// declared convergence.
    pub iterations: u32,
    /// Final objective, for the solvers that have one.
    pub objective: Option<f64>,
}

/// Result of `UNCERTAINTY`: the per-voxel Laplace map for a finished fit.
#[derive(Debug, Clone, PartialEq)]
pub struct UncertaintyOutcome {
    /// One entry per voxel, in g cm⁻³. `NaN` where no ray constrains it.
    pub sigma: Vec<f32>,
    /// Voxels the geometry cannot see, reported rather than shaped like a bar.
    pub unconstrained: u32,
    /// Whether the conjugate-gradient diagonal met its tolerance everywhere.
    pub converged: bool,
    /// The empirical map, present only when the caller paid for replicates.
    pub bootstrap: Option<BootstrapMap>,
}

/// `UNCERTAINTY`'s empirical answer, beside the Laplace map.
///
/// The Laplace map is the curvature of the likelihood at the fit; this one is
/// the spread of refits after re-drawing the counts from the fit's own `λ̂`. The
/// two are reported together because the places they disagree are the places a
/// Gaussian bar should not be trusted, which is the substantive result A11
/// records (`docs/calibration/bootstrap-a2-2d.md`).
#[derive(Debug, Clone, PartialEq)]
pub struct BootstrapMap {
    /// Standard deviation of the refits about their own mean, per voxel.
    pub sigma: Vec<f32>,
    /// 16th percentile of the refits, per voxel.
    pub lower: Vec<f32>,
    /// 84th percentile of the refits, per voxel.
    pub upper: Vec<f32>,
    /// Replicates that produced a refit of the right shape.
    pub replicates: u32,
    /// Cost of one replicate, or `-1.0` where the browser build has no clock.
    pub ms_per_replicate: f64,
    /// Mean absolute bias of the refits about the estimate, over all voxels.
    pub bias: f32,
    /// Largest relative disagreement with the Laplace map, or NaN if none.
    pub worst_ratio: f32,
}

/// The fit a `RECON` produced, kept so `UNCERTAINTY` can be asked about the
/// field that was shown and can refit with the budget that produced it.
struct StoredFit {
    density: Vec<f32>,
    /// Steps the solver actually took.
    iterations: u32,
}

/// Result of `POSTERIOR`: the sampled marginal, matching `Results.POSTERIOR`.
#[derive(Debug, Clone, PartialEq)]
pub struct SampledOutcome {
    /// Per-voxel σ of the marginal, in g cm⁻³.
    pub sigma: Vec<f32>,
    /// 15.87th percentile of the marginal, per voxel.
    pub lower: Vec<f32>,
    /// 84.13th percentile of the marginal, per voxel.
    pub upper: Vec<f32>,
    /// Voxels whose marginal never moved, reported rather than given a bar.
    pub frozen: u32,
    /// Trajectories run, including the discarded warmup.
    pub trajectories: u32,
    /// Draws kept per voxel after thinning.
    pub samples: u32,
}

/// Result of `MCMC`, matching `Results.MCMC` in the client.
#[derive(Debug, Clone, PartialEq)]
pub struct McmcOutcome {
    /// Post-burn-in samples, nine values each: centre, semi-axes, angles.
    pub samples: Vec<f32>,
    /// Whether split-`R̂` met the sampler's gate; false means no summary.
    pub converged: bool,
    /// 16th/84th percentile interval of each centre coordinate.
    pub centre: Option<[Bounds; 3]>,
    /// 16th/84th percentile interval of each semi-axis.
    pub semi: Option<[Bounds; 3]>,
    /// Worst split-`R̂`.
    pub r_hat: f32,
    /// Worst integrated autocorrelation time.
    pub tau: f32,
    /// Fraction of stretch proposals accepted.
    pub acceptance: f32,
    /// Nested-sampling `ln Z` over the same prior and likelihood.
    pub log_evidence: Option<f32>,
    /// `ln BF` against the no-void model; `None` if the null is degenerate.
    pub log_bayes_factor: Option<f32>,
}

/// Result of `SCAN`, matching `Results.SCAN` in the client.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanOutcome {
    /// `Z` at every voxel, from the best template scale at that position.
    pub z: Vec<f32>,
    /// The amplitude the winning scale fitted at each voxel, in `[0, 1]`.
    pub alpha_hat: Vec<f32>,
    /// The largest `Z` in the field.
    pub max_z: f32,
    /// Flat voxel index of that peak.
    pub voxel: u32,
    /// The amplitude at the peak: how much of the reference density is missing.
    pub peak_alpha: f32,
    /// Local one-sided `p` at the peak, from the score's normal tail.
    pub peak_p: f32,
    /// Number of template radii the scan ran.
    pub scales: u32,
    /// Wall clock for the transpose and back projection, in milliseconds, or
    /// `-1.0` in the browser, which has no clock to read.
    pub setup_ms: f64,
    /// Wall clock for the correlation itself, in milliseconds, or `-1.0` in the
    /// browser — the stage spec §6.5 budgets.
    pub correlate_ms: f64,
}

/// Result of `DESIGN`, matching `Results.DESIGN` in the client.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignOutcome {
    /// Asimov utility of each candidate placed alone, in candidate order.
    pub utility: Vec<f32>,
    /// All candidate indices, in greedy placement order.
    pub greedy_order: Vec<u32>,
}

/// Result of `PSF`, matching `Results.PSF` in the client.
#[derive(Debug, Clone, PartialEq)]
pub struct PsfOutcome {
    /// Local point-spread function, one entry per voxel.
    pub psf: Vec<f32>,
    /// Coverage rose packed as `[az, zen, weight]` triples, heaviest bin first.
    pub coverage: Vec<f32>,
}

/// Result of `SPRT`: the running evidence for the scan's own peak.
///
/// One `llr` per exposure window, with the band it was tested against, so a
/// Timeline can draw the decision without recomputing it. The trace is
/// **conditional on the stored dataset**: the windows are a multinomial split of
/// the counts that already exist, which is the exact conditional law of a Poisson
/// process's window counts given their total. It therefore shows the path a
/// dataset of this total took rather than a fresh stream, and `stopped_at` is a
/// statement about that path.
#[derive(Debug, Clone, PartialEq)]
pub struct SrtOutcome {
    /// Cumulative log-likelihood ratio after each window.
    pub llr: Vec<f32>,
    /// `A`: the upper Wald boundary, in nats.
    pub upper: f32,
    /// `B`: the lower boundary.
    pub lower: f32,
    /// Index of the crossing window, or `None` when the stream never left the
    /// band: undecided, not a null result.
    pub stopped_at: Option<u32>,
    /// Which boundary was reached: `upper`, `lower` or `none`.
    pub crossing: &'static str,
    /// Exposure of one window, in seconds.
    pub window_s: f32,
    /// Windows consumed, which is fewer than requested when the test stopped.
    pub windows: u32,
    /// Template centre the alternative was placed at, from the same scan.
    pub voxel: u32,
    /// Amplitude the scan fitted at that centre.
    pub alpha: f32,
}

/// Result of `LEE_CALIB`, matching `Results.LEE_CALIB` in the client.
#[derive(Debug, Clone, PartialEq)]
pub struct LeeOutcome {
    /// The observed scan's peak `Z`, from the same configuration the toys ran.
    pub peak_z: f32,
    /// Empirical global `p` at that peak: the fraction of toys that reached it.
    pub global_p_at_peak: f32,
    /// Toys the observed peak was matched or beaten by.
    pub toys_at_or_above_peak: u32,
    /// Toys the calibration ran.
    pub toys: u32,
    /// The largest maximum in the null, which bounds where the curve has toys.
    pub max_toy_z: f32,
    /// Extrapolated global-3 sigma threshold, absent when the Euler anchor never
    /// fired: an extrapolation from zero excursion sets would be the local `p`
    /// wearing a global label.
    pub z_at_3_sigma: Option<f32>,
    /// Toys whose maximum exceeded the anchor `u0` — the support behind
    /// `z_at_3_sigma`.
    pub toys_above_u0: u32,
    /// Mean Euler characteristic of the toys' excursion set at `u0`.
    ///
    /// This is the normalisation the Gross–Vitells extrapolation scales by, and
    /// the page draws that extrapolation: it crosses the boundary rather than
    /// being re-derived in JavaScript, where it could quietly disagree with the
    /// threshold computed here from the same number.
    pub mean_euler_at_u0: f32,
    /// Standard error of that mean, which the drawn extrapolation bands by.
    pub euler_stderr: f32,
    /// Global `p` at 0, 0.05, …, 6 sigma.
    pub curve: Vec<f32>,
}

/// Result of `BUILD_SYSTEM`, matching `Results.BUILD_SYSTEM` in the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildSummary {
    /// The content key the client supplied.
    pub system_key: String,
    /// Ray cells: one row per detector bin.
    pub rows: u32,
    /// Voxels: the grid size, including voxels no ray touches.
    pub cols: u32,
    /// Non-zero path lengths in the CSR operator.
    pub nnz: u32,
    /// Voxels per axis of the grid the operator was rasterised on.
    ///
    /// `rows` and `cols` are the operator's shape — ray cells and voxels — which
    /// says how many unknowns there are but not how the field is laid out. A
    /// renderer needs the layout, and the alternative was re-parsing the scene
    /// document in JavaScript, where it could disagree with the rasteriser that
    /// actually built the operator.
    pub grid: [u32; 2],
}

struct StoredSystem {
    system: System,
    scene: SceneSpec,
}

struct StoredExpected {
    /// `λ_i / t` in counts per second, so exposure stays a free parameter.
    rate_per_s: Vec<f32>,
    /// `(∂λ_i/∂X_i) / t`, the forward model's exact gradient per second.
    ///
    /// The scan needs `∂λ/∂X` and nothing else about the model, and it has to be
    /// the derivative of the same law that produced the rates. Finite-differencing
    /// `rate_per_s` would evaluate a different function whenever the exposure is
    /// not tiny, and it is the derivative at the ray's own opacity that the
    /// Fisher term is defined on.
    drate_per_s: Vec<f32>,
    /// The scene the counts came from, mixed into the simulator's stream ids.
    scene_key: u64,
    /// The system the rates belong to, so `RECON` can find its operator.
    system_key: String,
    /// The fidelity these rates were evaluated at.
    ///
    /// An override applies to this observation, not to the scene, so a solver
    /// has to be told which model its data obeys rather than re-reading the
    /// scene and guessing.
    fidelity: Fidelity,
}

/// The counts a `SIMULATE` drew, kept so `RECON` can fit them.
///
/// The counts key names the whole observation: the operator, the physics and the
/// data. A solver handed counts alone would have to assume a flux table, an
/// exposure and a fidelity — three ways to fit the wrong model while every
/// convergence test still passed.
struct StoredCounts {
    /// The expected-count vector the counts were drawn from.
    expected_key: String,
    /// The exposure they were drawn at.
    exposure_s: f32,
    counts: Vec<u32>,
}

/// The stateful compute core behind the façade.
///
/// Everything here is plain Rust: the `wasm-bindgen` layer below it only moves
/// arrays across the boundary, so the behaviour is tested without a browser or a
/// WASM runtime.
#[derive(Default)]
pub struct Core {
    systems: HashMap<String, StoredSystem>,
    expected: HashMap<String, StoredExpected>,
    counts: HashMap<String, StoredCounts>,
    /// The density each `RECON` produced, so `UNCERTAINTY` can be asked about
    /// the fit that was shown rather than about a field the caller re-sends.
    fits: HashMap<String, StoredFit>,
    /// The flux table is ~megabytes of interpolation data; build it once.
    flux: Option<FluxTable>,
}

/// Everything one counts key names, as the scan and its calibration read it.
///
/// Both stages need exactly these pieces, and they must agree: the toys are drawn
/// from the same λ⁰ the data was tested against. Deriving them twice is how the
/// page would end up calibrating a different detector than the one it scanned, so
/// the assembly happens once, here.
struct Observation<'a> {
    system: &'a System,
    scene: &'a SceneSpec,
    counts: Vec<f32>,
    lambda0: Vec<f32>,
    dlambda_dx: Vec<f32>,
    density: Vec<f32>,
    /// Exposure the counts were drawn at, in seconds. The rates are already
    /// multiplied by it, so a task that divides them into windows has to know
    /// how long one window is.
    exposure_s: f32,
}

impl Observation<'_> {
    /// The likelihood problem a scan, or one of its toys, is evaluated on.
    fn problem(&self) -> ScanProblem<'_> {
        ScanProblem {
            system: self.system,
            counts: &self.counts,
            lambda0: &self.lambda0,
            dlambda_dx: &self.dlambda_dx,
            density: &self.density,
            attenuation_gcm2: self.scene.forward_params().l0_attenuation_gcm2,
        }
    }
}

/// Validates a template bank and builds the scan configuration.
///
/// Shared so `SCAN` and `LEE_CALIB` refuse the same banks: a calibration run over
/// a different bank than the scan would answer a different question.
fn scan_config(scales_voxels: &[f32], profile_nuisances: bool) -> Result<ScanConfig, CoreError> {
    if scales_voxels.is_empty() {
        return Err(CoreError::new(
            "scales",
            "a scan needs at least one template radius",
        ));
    }
    if scales_voxels.len() > MAX_SCAN_SCALES {
        return Err(CoreError::new(
            "scales",
            format!(
                "{} template radii exceeds the {MAX_SCAN_SCALES} one scan will run",
                scales_voxels.len()
            ),
        ));
    }
    if let Some(bad) = scales_voxels
        .iter()
        .find(|radius| !radius.is_finite() || **radius <= 0.0)
    {
        return Err(CoreError::new(
            "scales",
            format!("template radii must be finite and positive, got {bad}"),
        ));
    }
    Ok(ScanConfig {
        scales_voxels: scales_voxels.to_vec(),
        profile_nuisances,
        ..ScanConfig::default()
    })
}

/// Largest candidate set a single `DESIGN` will evaluate.
///
/// Every candidate builds its own system and evaluates every void hypothesis,
/// so the cost is linear in the count; 64 is past what a page can draw as a
/// ring of next-detector choices and keeps a malformed request bounded.
const MAX_DESIGN_CANDIDATES: u32 = 64;

/// Conjugate-gradient budget for one `PSF` solve.
///
/// The local point-spread function is one column of `(LᵀWL + εI)⁻¹`; the
/// benchmark in `umbra-vis` runs 400 iterations against its 50 ms budget.
const PSF_ITERATIONS: usize = 400;

/// Tikhonov term for the `PSF` normal equations.
///
/// Small enough not to widen a constrained voxel's response, large enough that
/// an unseen voxel returns a localised function instead of diverging.
const PSF_EPSILON: f32 = 1e-6;

impl Core {
    /// An empty core: no systems, no expected counts.
    pub fn new() -> Self {
        Self::default()
    }

    /// `BUILD_SYSTEM`: parses the scene document and assembles the path-length
    /// operator.
    ///
    /// The scene crosses the boundary as the §8.1 document, not as a reshaped
    /// JavaScript object, so the strict loader (unknown keys rejected, units
    /// checked, geometry required to lie inside the grid) is the only door in.
    /// Rebuilding a key that is already present is allowed and idempotent: a
    /// content key names one operator, so the second build produces the same
    /// thing.
    pub fn build_system(
        &mut self,
        system_key: &str,
        scene_json: &str,
    ) -> Result<BuildSummary, CoreError> {
        let scene = SceneSpec::from_json_str(scene_json)
            .map_err(|error| CoreError::new("scene", error.to_string()))?;
        let system = build_system_2d(&scene.to_scene_2d());
        let summary = BuildSummary {
            system_key: system_key.to_string(),
            rows: system.ray_count() as u32,
            cols: system.voxel_count() as u32,
            nnz: system.l.indices.len() as u32,
            grid: scene.grid.n,
        };
        self.systems
            .insert(system_key.to_string(), StoredSystem { system, scene });
        Ok(summary)
    }

    /// `EXPECTED`: evaluates λ for a density field and remembers the per-second
    /// rate for `SIMULATE`.
    ///
    /// `level` overrides the scene's fidelity for this evaluation only. The
    /// system does not depend on the fidelity — path lengths are geometry — so a
    /// fidelity change invalidates the expected counts and nothing else, which
    /// is why the level travels with this task rather than with `BUILD_SYSTEM`.
    pub fn expected(
        &mut self,
        system_key: &str,
        expected_key: &str,
        density: &[f32],
        level: Option<&str>,
    ) -> Result<Vec<f32>, CoreError> {
        let stored = self.systems.get(system_key).ok_or_else(|| {
            CoreError::new(
                "unknown_system",
                format!("no system for key `{system_key}`: run BUILD_SYSTEM first"),
            )
        })?;
        let fidelity = match level {
            Some(id) => fidelity_from_id(id).ok_or_else(|| {
                CoreError::new("level", format!("unknown fidelity `{id}` (L0, L1, L2)"))
            })?,
            None => stored.scene.physics.level,
        };
        let voxels = stored.system.voxel_count();
        if density.len() < voxels {
            return Err(CoreError::new(
                "density",
                format!(
                    "density has {} values but the grid has {voxels} voxels",
                    density.len()
                ),
            ));
        }
        let exposure = stored.scene.exposure_s;
        let scene_key = stored.scene.scene_key();
        let params = stored.scene.forward_params();
        let flux = self.flux.get_or_insert_with(generate_default);
        let evaluated = expected_counts(&stored.system, density, flux, fidelity, exposure, &params);
        // `exposure > 0` is a scene invariant, so this division cannot blow up.
        let rate_per_s: Vec<f32> = evaluated
            .lambda
            .iter()
            .map(|lambda| lambda / exposure)
            .collect();
        let drate_per_s: Vec<f32> = evaluated
            .dlambda_dx
            .iter()
            .map(|slope| slope / exposure)
            .collect();
        self.expected.insert(
            expected_key.to_string(),
            StoredExpected {
                rate_per_s,
                drate_per_s,
                scene_key,
                system_key: system_key.to_string(),
                fidelity,
            },
        );
        Ok(evaluated.lambda)
    }

    /// The scene's own voxel field: what `EXPECTED` evaluates when the caller
    /// has no override.
    ///
    /// Exposed so a client can run the pipeline for the scene as authored
    /// without re-implementing the rasteriser in JavaScript, where it would
    /// drift from the one the physics is tested against.
    pub fn scene_density(&self, system_key: &str) -> Result<Vec<f32>, CoreError> {
        match self.systems.get(system_key) {
            Some(stored) => Ok(stored.scene.density()),
            None => Err(CoreError::new(
                "unknown_system",
                format!("no system for key `{system_key}`: run BUILD_SYSTEM first"),
            )),
        }
    }

    /// `EVENT_MC`: samples muons through the built system's own ray cells.
    ///
    /// Each cell's opacity is `(L ρ)_i` — the same number `EXPECTED` evaluated —
    /// so the event model samples the scene the counts came from rather than a
    /// second rasterisation of it. `tracks` is how many muons to draw, not how
    /// many survive; the survivors are the answer, and their per-cell histogram
    /// is what the χ² test compares with λ.
    pub fn event_mc(
        &mut self,
        system_key: &str,
        seed: u64,
        tracks: u32,
    ) -> Result<Tracks, CoreError> {
        let stored = self.systems.get(system_key).ok_or_else(|| {
            CoreError::new(
                "unknown_system",
                format!("no system for key `{system_key}`: run BUILD_SYSTEM first"),
            )
        })?;
        let scene_key = stored.scene.scene_key();
        let density = stored.scene.density();
        let opacities = stored.system.opacity(&density);
        let bins: Vec<RayBin> = stored
            .system
            .rays
            .iter()
            .map(|ray| RayBin {
                det: ray.det,
                origin: stored
                    .system
                    .detector_pose(ray.det)
                    .map(|pose| pose.position)
                    .unwrap_or([0.0; 3]),
                direction: [ray.zen.sin(), ray.zen.cos(), 0.0],
                k_scale: ray.k_scale,
            })
            .collect();
        let config = EventConfig {
            events: tracks as usize,
            seed,
            scene_key,
            ..EventConfig::default()
        };
        let flux = self.flux.get_or_insert_with(generate_default);
        Ok(event_mc(&bins, flux, &config, |index, _| opacities[index]))
    }

    /// `SIMULATE`: Poisson counts at an arbitrary exposure.
    ///
    /// Counts are drawn per ray from a stream keyed by `(seed, scene, ray)`, so
    /// the same seed reproduces the same dataset however the tasks were
    /// scheduled — the counter-based contract of spec §4.7 — while a different
    /// scene with the same seed is an independent universe.
    pub fn simulate(
        &mut self,
        counts_key: &str,
        expected_key: &str,
        seed: u64,
        exposure_s: f32,
    ) -> Result<Vec<u32>, CoreError> {
        let stored = self.expected.get(expected_key).ok_or_else(|| {
            CoreError::new(
                "unknown_expected",
                format!("no expected counts for key `{expected_key}`: run EXPECTED first"),
            )
        })?;
        if !exposure_s.is_finite() || exposure_s < 0.0 {
            return Err(CoreError::new(
                "exposure",
                format!("exposure {exposure_s} s must be finite and non-negative"),
            ));
        }
        let counts = if exposure_s == 0.0 {
            vec![0u32; stored.rate_per_s.len()]
        } else {
            let mut counts = Vec::with_capacity(stored.rate_per_s.len());
            for (ray, rate) in stored.rate_per_s.iter().enumerate() {
                let mean = f64::from(*rate) * f64::from(exposure_s);
                let stream = stream_id(stored.scene_key, TASK_SIMULATE, ray as u64);
                let mut rng = Philox::new(seed, stream);
                counts.push(rng.poisson(mean.max(0.0)).min(u64::from(u32::MAX)) as u32);
            }
            counts
        };
        // Kept so the next task can fit them: the counts are the observation
        // `RECON` is asked about, and its own key names them.
        self.counts.insert(
            counts_key.to_string(),
            StoredCounts {
                expected_key: expected_key.to_string(),
                exposure_s,
                counts: counts.clone(),
            },
        );
        Ok(counts)
    }

    /// `RECON`: runs one solver over the counts a `SIMULATE` drew.
    ///
    /// The counts key names the observation, so the operator, the flux table,
    /// the fidelity and the exposure all come from what produced the data rather
    /// than from what the caller believes.
    pub fn recon(
        &mut self,
        counts_key: &str,
        solver: &str,
        params: &BTreeMap<String, f64>,
        iterations: u32,
    ) -> Result<ReconOutcome, CoreError> {
        if iterations == 0 {
            return Err(CoreError::new(
                "iterations",
                "recon needs at least one iteration",
            ));
        }
        if iterations > MAX_RECON_ITERATIONS {
            return Err(CoreError::new(
                "iterations",
                format!(
                    "{iterations} iterations exceeds the {MAX_RECON_ITERATIONS} a worker will run"
                ),
            ));
        }
        let stored_counts = self.counts.get(counts_key).ok_or_else(|| {
            CoreError::new(
                "unknown_counts",
                format!("no counts for key `{counts_key}`: run SIMULATE first"),
            )
        })?;
        let expected_key = stored_counts.expected_key.clone();
        let exposure_s = stored_counts.exposure_s;
        let counts_u32 = stored_counts.counts.clone();
        let stored_expected = self.expected.get(&expected_key).ok_or_else(|| {
            CoreError::new(
                "unknown_expected",
                format!("counts `{counts_key}` name missing expected counts `{expected_key}`"),
            )
        })?;
        let system_key = stored_expected.system_key.clone();
        let fidelity = stored_expected.fidelity;
        let stored = self.systems.get(&system_key).ok_or_else(|| {
            CoreError::new(
                "unknown_system",
                format!("no system for key `{system_key}`: run BUILD_SYSTEM first"),
            )
        })?;
        if counts_u32.len() != stored.system.ray_count() {
            return Err(CoreError::new(
                "counts",
                format!(
                    "{} counts for {} rays: the dataset does not match its operator",
                    counts_u32.len(),
                    stored.system.ray_count()
                ),
            ));
        }
        let counts: Vec<f32> = counts_u32.iter().map(|count| *count as f32).collect();
        let flux = self.flux.get_or_insert_with(generate_default);
        let problem = Problem::new(
            &stored.system,
            &counts,
            flux,
            fidelity,
            exposure_s,
            stored.scene.forward_params(),
        );
        let outcome = match solver {
            "a1-transmission-em" => {
                if fidelity != Fidelity::L0 {
                    // A1's model is Beer–Lambert. On L1 or L2 data it is a model
                    // error, not a tuning choice, and the solver asserts that;
                    // refusing here keeps the failure a coded error instead of a
                    // panic inside a worker.
                    return Err(CoreError::new(
                        "fidelity",
                        "a1-transmission-em assumes L0 data; use a2-poisson-map for this scene",
                    ));
                }
                let mut config = A1Config::from_scene(&stored.scene);
                apply_a1(&mut config, params)?;
                drive(
                    TransmissionEm::with_start(&problem, config, &Start::default()),
                    iterations,
                )
            }
            "a2-poisson-map" => {
                let mut config = A2Config::from_scene(&stored.scene);
                apply_a2(&mut config, params)?;
                drive(
                    PoissonMap::init(&problem, &config, &Start::default()),
                    iterations,
                )
            }
            other => {
                return Err(CoreError::new(
                    "unimplemented",
                    format!(
                        "solver `{other}` has no worker entry point yet; a1-transmission-em and a2-poisson-map are wired"
                    ),
                ));
            }
        };
        // Everything the error bars need is already here; storing the field
        // makes `UNCERTAINTY` a question about the fit that was shown, not about
        // a second copy the caller could have altered.
        self.fits.insert(
            counts_key.to_string(),
            StoredFit {
                density: outcome.density.clone(),
                iterations: outcome.iterations,
            },
        );
        Ok(outcome)
    }

    /// `UNCERTAINTY`: the per-voxel Laplace σ map for a finished `RECON`.
    ///
    /// The map is a boundary task of its own rather than part of `RECON` because
    /// it costs one conjugate-gradient solve per voxel, and a solver sweep that
    /// already ran 400 iterations should not pay for it when no card asks. The
    /// prior is the one the fit used: A2's TV majoriser, or none for A1, whose
    /// card is a data-only Fisher map.
    ///
    /// Voxels no ray responds to come back as `NaN` rather than as a fabricated
    /// width; the count is reported separately so a card can say "unconstrained"
    /// instead of drawing a bar it did not measure.
    pub fn uncertainty(
        &self,
        counts_key: &str,
        solver: &str,
        replicates: u32,
    ) -> Result<UncertaintyOutcome, CoreError> {
        self.uncertainty_at(counts_key, solver, replicates, None, None)
    }

    /// `UNCERTAINTY` for a caller that holds the field itself.
    ///
    /// The pool hands each task to whichever worker is free, so a cached `RECON`
    /// answers from the cache without leaving the fit behind in that worker. A
    /// second question about the same counts — the bootstrap — therefore has to
    /// carry the field it describes, and the number of steps that produced it;
    /// otherwise it lands on a worker with no `fits` entry and fails with
    /// `unknown_fit`. The page sends the field it drew, so the map still
    /// describes the fit that was shown.
    pub fn uncertainty_at(
        &self,
        counts_key: &str,
        solver: &str,
        replicates: u32,
        density: Option<&[f32]>,
        iterations: Option<u32>,
    ) -> Result<UncertaintyOutcome, CoreError> {
        if replicates > MAX_BOOTSTRAP_REPLICATES {
            return Err(CoreError::new(
                "replicates",
                format!(
                    "{replicates} bootstrap replicates exceeds the {MAX_BOOTSTRAP_REPLICATES} one task will run"
                ),
            ));
        }
        let fit = self.fits.get(counts_key);
        let (density, budget) = match (density, fit) {
            (Some(given), _) => (given, iterations.unwrap_or(20).max(1)),
            (None, Some(stored)) => (&stored.density[..], stored.iterations.max(1)),
            (None, None) => {
                return Err(CoreError::new(
                    "unknown_fit",
                    format!("no reconstruction for `{counts_key}`: run RECON first"),
                ))
            }
        };
        let stored_counts = self.counts.get(counts_key).ok_or_else(|| {
            CoreError::new(
                "unknown_counts",
                format!("no counts for key `{counts_key}`: run SIMULATE first"),
            )
        })?;
        let stored_expected = self
            .expected
            .get(&stored_counts.expected_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_expected",
                    format!(
                        "counts `{counts_key}` name missing expected counts `{}`",
                        stored_counts.expected_key
                    ),
                )
            })?;
        let stored = self
            .systems
            .get(&stored_expected.system_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_system",
                    format!(
                        "no system for key `{}`: run BUILD_SYSTEM first",
                        stored_expected.system_key
                    ),
                )
            })?;
        let counts: Vec<f32> = stored_counts
            .counts
            .iter()
            .map(|count| *count as f32)
            .collect();
        let flux = self
            .flux
            .as_ref()
            .ok_or_else(|| CoreError::new("flux", "no flux table: run BUILD_SYSTEM first"))?;
        if replicates > 0
            && solver == "a1-transmission-em"
            && stored_expected.fidelity != Fidelity::L0
        {
            // The refit runs the same solver on new counts, and A1's model is
            // Beer–Lambert: on L1 data that is a model error, and the solver
            // asserts it. Refuse here so the failure stays a coded error instead
            // of a panic inside a worker.
            return Err(CoreError::new(
                "fidelity",
                "a1-transmission-em assumes L0 data; use a2-poisson-map for this scene",
            ));
        }
        let problem = Problem::new(
            &stored.system,
            &counts,
            flux,
            stored_expected.fidelity,
            stored_counts.exposure_s,
            stored.scene.forward_params(),
        );
        let (kind, prior) = match solver {
            "a1-transmission-em" => (SolverKind::TransmissionEm, None),
            "a2-poisson-map" => {
                let config = A2Config::from_scene(&stored.scene);
                (
                    SolverKind::PoissonMap,
                    Some(tv_curvature(
                        &problem,
                        density,
                        config.beta,
                        config.huber_eps,
                    )),
                )
            }
            other => {
                return Err(CoreError::new(
                    "unimplemented",
                    format!("solver `{other}` has no uncertainty entry point yet"),
                ));
            }
        };
        let card = ResultCard::new(
            kind,
            &problem,
            density,
            prior.as_ref(),
            &LaplaceConfig::default(),
        );
        let sigma: Vec<f32> = card
            .sigma
            .sigma
            .iter()
            .map(|entry| match entry {
                Uncertainty::Sigma(value) => *value,
                Uncertainty::Unconstrained => f32::NAN,
            })
            .collect();
        // The empirical map, when it was paid for. The refit is the solver that
        // produced the field, run for the budget it actually used, so the spread
        // describes this pipeline rather than a solver swapped in to measure it.
        let bootstrap = if replicates == 0 {
            None
        } else {
            let observations = PoissonProblem {
                system: &stored.system,
                flux,
                fidelity: stored_expected.fidelity,
                exposure_s: stored_counts.exposure_s,
                params: stored.scene.forward_params(),
            };
            let map = bootstrap_sigma(
                &observations,
                density,
                replicates,
                seed_from_key(counts_key),
                |counts: &[f32]| {
                    let problem = Problem::new(
                        &stored.system,
                        counts,
                        flux,
                        stored_expected.fidelity,
                        stored_counts.exposure_s,
                        stored.scene.forward_params(),
                    );
                    match solver {
                        "a1-transmission-em" => {
                            let config = A1Config::from_scene(&stored.scene);
                            drive(
                                TransmissionEm::with_start(&problem, config, &Start::default()),
                                budget,
                            )
                            .density
                        }
                        _ => {
                            let config = A2Config::from_scene(&stored.scene);
                            drive(
                                PoissonMap::init(&problem, &config, &Start::default()),
                                budget,
                            )
                            .density
                        }
                    }
                },
            );
            let bias = if map.bias.is_empty() {
                0.0
            } else {
                map.bias.iter().map(|entry| entry.abs()).sum::<f32>() / map.bias.len() as f32
            };
            let disagreement = worst_ratio(&sigma, &map.sigma).unwrap_or(f32::NAN);
            Some(BootstrapMap {
                sigma: map.sigma,
                lower: map.lower,
                upper: map.upper,
                replicates: map.replicates,
                ms_per_replicate: map.ms_per_replicate,
                bias,
                worst_ratio: disagreement,
            })
        };
        Ok(UncertaintyOutcome {
            sigma,
            unconstrained: card.unconstrained() as u32,
            converged: card.has_error_bars(),
            bootstrap,
        })
    }

    /// `POSTERIOR`: the sampled marginal for stored counts, read as a σ map.
    ///
    /// One HMC chain on the same potential A2's penalty defines. This is the map
    /// A11 measured to cover — the Laplace map is a local approximation and the
    /// refit bootstrap is 12× too narrow — and it is a task of its own because a
    /// chain that fits costs tens of seconds, which a card should pay only when
    /// it has asked to.
    ///
    /// The budget is the campaign's rather than a cheaper one on purpose: at
    /// 2 000 trajectories the recorded run is 4 700 nats worse than the truth's
    /// likelihood with `R̂` still at 1.000, so a short chain is a confident wrong
    /// answer rather than a faster right one. `warmup` and `thin` are the
    /// caller's, since they change the cost without changing the target.
    pub fn posterior(
        &self,
        counts_key: &str,
        steps: u32,
        leapfrogs: u32,
        warmup: u32,
        thin: u32,
    ) -> Result<SampledOutcome, CoreError> {
        if steps == 0 || steps > MAX_POSTERIOR_STEPS {
            return Err(CoreError::new(
                "steps",
                format!(
                    "{steps} trajectories is outside the 1..={MAX_POSTERIOR_STEPS} a worker will run"
                ),
            ));
        }
        if leapfrogs == 0 || leapfrogs > MAX_POSTERIOR_LEAPFROGS {
            return Err(CoreError::new(
                "leapfrogs",
                format!(
                    "{leapfrogs} leapfrogs is outside the 1..={MAX_POSTERIOR_LEAPFROGS} a trajectory may take"
                ),
            ));
        }
        let stored_counts = self.counts.get(counts_key).ok_or_else(|| {
            CoreError::new(
                "unknown_counts",
                format!("no counts for key `{counts_key}`: run SIMULATE first"),
            )
        })?;
        let stored_expected = self
            .expected
            .get(&stored_counts.expected_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_expected",
                    format!(
                        "counts `{counts_key}` name missing expected counts `{}`",
                        stored_counts.expected_key
                    ),
                )
            })?;
        let stored = self
            .systems
            .get(&stored_expected.system_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_system",
                    format!(
                        "no system for key `{}`: run BUILD_SYSTEM first",
                        stored_expected.system_key
                    ),
                )
            })?;
        if !matches!(stored.system.grid, umbra_core::GridAny::Two(_)) {
            // The penalty's edges come from the grid's neighbours and the 2-D
            // stencil is the one A2 minimises; a 3-D operator would need a 3-D
            // stencil, and the sampler panics rather than approximating it.
            return Err(CoreError::new(
                "grid",
                "the field sampler's penalty is two-dimensional; this operator is not",
            ));
        }
        let counts: Vec<f32> = stored_counts
            .counts
            .iter()
            .map(|count| *count as f32)
            .collect();
        let flux = self
            .flux
            .as_ref()
            .ok_or_else(|| CoreError::new("flux", "no flux table: run BUILD_SYSTEM first"))?;
        let tuning = A2Config::from_scene(&stored.scene);
        let problem = FieldProblem {
            system: &stored.system,
            counts: Some(&counts),
            flux,
            fidelity: stored_expected.fidelity,
            exposure_s: stored_counts.exposure_s,
            params: stored.scene.forward_params(),
            prior: FieldPrior {
                beta: tuning.beta,
                huber_eps: tuning.huber_eps,
                rho_max: tuning.rho_max,
            },
        };
        let chain = sample_field(
            &problem,
            HmcConfig {
                steps,
                leapfrogs,
                warmup,
                thin,
                ..HmcConfig::default()
            },
            seed_from_key(counts_key),
        );
        let map = SampledSigma::from_chain(&chain);
        Ok(SampledOutcome {
            sigma: map.sigma,
            lower: map.lower,
            upper: map.upper,
            frozen: map.frozen as u32,
            trajectories: chain.trajectories,
            samples: chain.samples,
        })
    }

    /// The observation a counts key names: operator, λ⁰, ∂λ/∂X and the density.
    ///
    /// `SCAN` and `LEE_CALIB` both need exactly this, and the calibration must
    /// draw its toys from the *same* λ⁰ the data was tested against — so the two
    /// share one derivation rather than each reading the stores its own way.
    fn observation(&self, counts_key: &str) -> Result<Observation<'_>, CoreError> {
        let stored_counts = self.counts.get(counts_key).ok_or_else(|| {
            CoreError::new(
                "unknown_counts",
                format!("no counts for key `{counts_key}`: run SIMULATE first"),
            )
        })?;
        let stored_expected = self
            .expected
            .get(&stored_counts.expected_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_expected",
                    format!(
                        "counts `{counts_key}` name missing expected counts `{}`",
                        stored_counts.expected_key
                    ),
                )
            })?;
        let stored = self
            .systems
            .get(&stored_expected.system_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_system",
                    format!(
                        "no system for key `{}`: run BUILD_SYSTEM first",
                        stored_expected.system_key
                    ),
                )
            })?;
        if stored_counts.counts.len() != stored.system.ray_count() {
            return Err(CoreError::new(
                "counts",
                format!(
                    "{} counts for {} rays: the dataset does not match its operator",
                    stored_counts.counts.len(),
                    stored.system.ray_count()
                ),
            ));
        }
        // The scan fits the observation, so it needs λ and ∂λ/∂X at the exposure
        // the counts were drawn at, not the per-second rate the core stores.
        let exposure = stored_counts.exposure_s;
        let lambda0: Vec<f32> = stored_expected
            .rate_per_s
            .iter()
            .map(|rate| rate * exposure)
            .collect();
        let dlambda_dx: Vec<f32> = stored_expected
            .drate_per_s
            .iter()
            .map(|slope| slope * exposure)
            .collect();
        let counts: Vec<f32> = stored_counts
            .counts
            .iter()
            .map(|count| *count as f32)
            .collect();
        // H0 is the scene as authored: the template removes a fraction of *this*
        // density, so the same fraction inside dense rock removes more opacity —
        // and scores higher — than it would in air.
        let density = stored.scene.density();
        Ok(Observation {
            system: &stored.system,
            scene: &stored.scene,
            counts,
            lambda0,
            dlambda_dx,
            density,
            exposure_s: exposure,
        })
    }

    /// `MCMC`: A7's posterior for an axis-aligned ellipse void.
    ///
    /// The model is the scene's own physics, not a proxy: a proposed ellipse
    /// shortens each ray's path through rock by its chord `ℓ`, so the ray's
    /// opacity becomes `X_ref − ρ_bulk ℓ` and `ray_lambda` gives the expected
    /// counts there. The out-of-plane parameters are held at zero — the built
    /// operator is a 2-D slice, whose rays all lie in `z = 0`, and an ellipsoid's
    /// in-plane chord does not depend on its out-of-plane semi-axis — so the
    /// model is exact for this geometry rather than a projection of it.
    ///
    /// The prior is the caller's box on the centre and the semi-axes; the
    /// orientation is fixed axis-aligned, which is stated in the card's caption
    /// because the default scene's void is a capsule along `x`.
    pub fn mcmc(
        &mut self,
        counts_key: &str,
        centre: &[f32],
        semi: &[f32],
        walkers: u32,
        steps: u32,
    ) -> Result<McmcOutcome, CoreError> {
        let stored_counts = self.counts.get(counts_key).ok_or_else(|| {
            CoreError::new(
                "unknown_counts",
                format!("no counts for key `{counts_key}`: run SIMULATE first"),
            )
        })?;
        let stored_expected = self
            .expected
            .get(&stored_counts.expected_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_expected",
                    format!(
                        "counts `{counts_key}` name missing expected counts `{}`",
                        stored_counts.expected_key
                    ),
                )
            })?;
        let stored = self
            .systems
            .get(&stored_expected.system_key)
            .ok_or_else(|| {
                CoreError::new(
                    "unknown_system",
                    format!(
                        "no system for key `{}`: run BUILD_SYSTEM first",
                        stored_expected.system_key
                    ),
                )
            })?;
        if stored.system.poses.is_empty() {
            return Err(CoreError::new(
                "no_poses",
                "the system carries no detector poses, so 3-D rays cannot be built",
            ));
        }
        // Clone the pieces out of the borrow before taking `flux` mutably.
        let system = stored.system.clone();
        let scene = stored.scene.clone();
        let counts: Vec<f32> = stored_counts.counts.iter().map(|n| *n as f32).collect();
        let exposure = stored_counts.exposure_s;
        let fidelity = stored_expected.fidelity;

        let flux = self.flux.get_or_insert_with(generate_default);
        let bulk_density = vec![scene.physics.rho_bulk; system.voxel_count()];
        let bulk = expected_counts(
            &system,
            &bulk_density,
            flux,
            fidelity,
            scene.exposure_s,
            &scene.forward_params(),
        );
        let params = scene.forward_params();
        let rho = scene.physics.rho_bulk;

        // One origin and direction per ray, in the slice plane.
        let mut rays: Vec<([f32; 3], [f32; 3])> = Vec::with_capacity(system.rays.len());
        for ray in &system.rays {
            let pose = system
                .poses
                .get(ray.det as usize)
                .ok_or_else(|| CoreError::new("no_poses", "a ray names a detector with no pose"))?;
            let origin = [pose.position[0], pose.position[1], 0.0];
            let dir = [ray.zen.sin(), ray.zen.cos(), 0.0];
            rays.push((origin, dir));
        }

        // Each slice is `[min0, min1, min2, max0, max1, max2]`; the out-of-plane
        // axis is fixed by the caller's own array, so all three axes share one
        // shape and the boundary stays narrow.
        let bounds = |values: &[f32], axis: usize| -> Result<Bounds, CoreError> {
            let low = *values
                .get(axis)
                .ok_or_else(|| CoreError::new("prior", format!("prior bound {axis} is missing")))?;
            let high = *values
                .get(axis + 3)
                .ok_or_else(|| CoreError::new("prior", format!("prior bound {axis} is missing")))?;
            if !(low.is_finite() && high.is_finite()) || high <= low {
                return Err(CoreError::new(
                    "prior",
                    format!("bound {axis} is empty: min {low} max {high}"),
                ));
            }
            Ok(Bounds {
                min: low,
                max: high,
            })
        };
        // The out-of-plane axis is fixed, so `min == max` is legal there and
        // only there; a free axis with an empty box is a caller error.
        let fixed = |values: &[f32], axis: usize| -> Result<Bounds, CoreError> {
            let low = *values
                .get(axis)
                .ok_or_else(|| CoreError::new("prior", format!("prior bound {axis} is missing")))?;
            let high = *values
                .get(axis + 3)
                .ok_or_else(|| CoreError::new("prior", format!("prior bound {axis} is missing")))?;
            if !(low.is_finite() && high.is_finite()) {
                return Err(CoreError::new("prior", "a fixed bound is not finite"));
            }
            Ok(Bounds {
                min: low,
                max: high,
            })
        };
        let centre_bounds = [bounds(centre, 0)?, bounds(centre, 1)?, fixed(centre, 2)?];
        let semi_bounds = [bounds(semi, 0)?, bounds(semi, 1)?, fixed(semi, 2)?];

        let map = |unit: &[f64; umbra_infer::sampler::DIMENSIONS]| -> Option<VoidParams> {
            let at = |bounds: &Bounds, offset: usize| -> Option<f32> {
                let u = unit[offset];
                if !(0.0..=1.0).contains(&u) {
                    return None;
                }
                Some((f64::from(bounds.min) + u * f64::from(bounds.span())) as f32)
            };
            let mut c = [0.0f32; 3];
            let mut semi = [0.0f32; 3];
            for axis in 0..3 {
                c[axis] = at(&centre_bounds[axis], axis)?;
                semi[axis] = at(&semi_bounds[axis], 3 + axis)?;
            }
            Some(VoidParams {
                c,
                semi,
                angles: [0.0; 3],
            })
        };

        let opacity = &bulk.opacity;
        let log_posterior = |unit: &[f64; umbra_infer::sampler::DIMENSIONS]| -> f64 {
            let Some(void) = map(unit) else {
                return f64::NEG_INFINITY;
            };
            let primitive = umbra_core::Primitive::Ellip {
                c: void.c,
                semi: void.semi,
                rot: umbra_core::Quat::IDENTITY,
            };
            let mut log_likelihood = 0.0f64;
            for (index, (origin, dir)) in rays.iter().enumerate() {
                let length = umbra_infer::chords::chord_len(&primitive, *origin, *dir);
                // A void removes rock; it cannot remove more than the path has.
                let x = (opacity[index] - rho * 100.0 * length).max(0.0);
                let (rate, _) = umbra_forward::expected::ray_lambda(
                    &system.rays[index],
                    x,
                    flux,
                    fidelity,
                    exposure,
                    &params,
                );
                let mean = f64::from(rate);
                if !mean.is_finite() || mean <= 0.0 {
                    return f64::NEG_INFINITY;
                }
                log_likelihood += f64::from(counts[index]) * mean.ln() - mean;
            }
            log_likelihood
        };

        let mut walkers = walkers.max(2 * umbra_infer::sampler::DIMENSIONS as u32);
        if walkers % 2 == 1 {
            walkers += 1;
        }
        let steps = steps.max(50);
        // Borrowed rather than moved: the same closure is integrated below, and
        // `&F` implements `Fn` for a closure `F`.
        let posterior = &log_posterior;
        let ensemble = umbra_infer::sampler::sample_with(
            posterior,
            umbra_infer::sampler::Config {
                walkers: walkers as usize,
                steps: steps as usize,
                burn_in: (steps / 5) as usize,
                stretch: 2.0,
                seed: 7,
            },
        );
        let summary = ensemble.summary_map(map);
        let centre = summary.clone().map(|summary| summary.centre);
        let semi = summary.clone().map(|summary| summary.semi);

        // Evidence over the same cube and the same likelihood. At 32 rays this
        // is tens of milliseconds, so it belongs in the task rather than behind
        // a second button — and a separate task would still be a synchronous
        // call that could not report progress while it ran.
        let mut null_log = 0.0f64;
        for (index, ray) in system.rays.iter().enumerate() {
            let (lambda, _) = umbra_forward::expected::ray_lambda(
                ray,
                bulk.opacity[index],
                flux,
                fidelity,
                exposure,
                &params,
            );
            if lambda <= 0.0 || !lambda.is_finite() {
                null_log = f64::NEG_INFINITY;
                break;
            }
            null_log += f64::from(counts[index]) * f64::from(lambda).ln() - f64::from(lambda);
        }
        let evidence = umbra_infer::nested::nested(
            |unit: &[f64]| {
                let mut point = [0.0f64; umbra_infer::sampler::DIMENSIONS];
                point.copy_from_slice(unit);
                log_posterior(&point)
            },
            umbra_infer::sampler::DIMENSIONS,
            64,
            11,
            4000,
        );
        let log_bayes_factor = if null_log.is_finite() {
            Some((evidence.log_z - null_log) as f32)
        } else {
            None
        };
        // Thin before crossing the boundary: a card draws quantiles, and 2000
        // samples give those to well under a pixel.
        let stride = (ensemble.samples.len() / 2000).max(1);
        let mut samples = Vec::with_capacity(ensemble.samples.len() / stride * 9);
        for unit in ensemble.samples.iter().step_by(stride) {
            if let Some(void) = map(unit) {
                samples.extend_from_slice(&void.c);
                samples.extend_from_slice(&void.semi);
                samples.extend_from_slice(&void.angles);
            }
        }
        Ok(McmcOutcome {
            samples,
            converged: summary.is_some(),
            centre,
            semi,
            r_hat: ensemble.r_hat as f32,
            tau: ensemble.tau as f32,
            acceptance: ensemble.acceptance() as f32,
            log_evidence: Some(evidence.log_z as f32),
            log_bayes_factor,
        })
    }

    /// `SCAN`: the A6 multi-scale score scan over the counts a `SIMULATE` drew.
    ///
    /// `H0` is the scene the counts came from — its own density, its own flux
    /// table, its fidelity and the exposure they were drawn at — so the test
    /// asks the only question a landmark-free scan can answer: does this data
    /// prefer a deficit of `α` × (reference density) inside a disc of some radius
    /// *anywhere*, and where is that best?
    ///
    /// This is the score scan, not the refined likelihood ratio. `refine_lrt`
    /// assumes the L0 transmission law, and the default scene is L1, so refining
    /// here would fit a law the counts were not drawn from. The reported `Z` is a
    /// local score significance, which is what a picture of the field should be.
    pub fn scan(
        &self,
        counts_key: &str,
        scales_voxels: &[f32],
        profile_nuisances: bool,
    ) -> Result<ScanOutcome, CoreError> {
        let config = scan_config(scales_voxels, profile_nuisances)?;
        let observation = self.observation(counts_key)?;
        let problem = observation.problem();
        // The peak and the field in one walk: both come from the same candidate
        // set, and walking it twice doubled the stage's cost for no second
        // answer.
        let (found, z, alpha_hat) = scan_with_map(&problem, &config);
        let peak = found.peak;
        Ok(ScanOutcome {
            max_z: peak.map_or(0.0, |candidate| candidate.z),
            voxel: peak.map_or(0, |candidate| candidate.voxel as u32),
            peak_alpha: peak.map_or(0.0, |candidate| candidate.alpha_hat),
            peak_p: peak.map_or(0.5, |candidate| candidate.local_p),
            setup_ms: millis(found.timing.setup),
            correlate_ms: millis(found.timing.correlate),
            scales: scales_voxels.len() as u32,
            z,
            alpha_hat,
        })
    }

    /// `LEE_CALIB`: how often background-only data reaches this scan's peak.
    ///
    /// Draws `toys` datasets from λ⁰ — the expected counts the observed data was
    /// itself tested against — scans each with the same template bank, and reports
    /// where the observed peak sits in that maximum-`Z` null. This is the layer
    /// that turns a local significance into a claim about the whole search: a
    /// 1.7 sigma peak at one of 1024 positions is not the same event as a 1.7
    /// sigma peak at a position chosen in advance.
    ///
    /// The curve is empirical, because that is what a few hundred toys can
    /// support. The extrapolated global-3 sigma threshold is reported only when
    /// the Euler anchor fired at all (`toys_above_u0 > 0`); extrapolating from
    /// zero excursion sets would quietly return the local `p` instead.
    pub fn lee_calib(
        &self,
        counts_key: &str,
        scales_voxels: &[f32],
        toys: u32,
        u0: f32,
    ) -> Result<LeeOutcome, CoreError> {
        if toys == 0 || toys > MAX_LEE_TOYS {
            return Err(CoreError::new(
                "toys",
                format!("a calibration needs 1..={MAX_LEE_TOYS} toys, got {toys}"),
            ));
        }
        if !u0.is_finite() || u0 <= 0.0 || u0 >= 6.0 {
            return Err(CoreError::new(
                "u0",
                format!("the Euler anchor must be finite and inside (0, 6) sigma, got {u0}"),
            ));
        }
        let config = scan_config(scales_voxels, false)?;
        let observation = self.observation(counts_key)?;
        let problem = observation.problem();
        let lee = LeeConfig { u0, dim: 2 };
        // One worker: the browser has no threads, and toy `t` depends only on
        // `(seed, t)`, so a split could not change the answer anyway.
        let calibration = lee_calibrate_with(&problem, &config, &lee, toys, BROWSER_LEE_SEED, 1);
        // The observed peak, from the configuration the toys were calibrated on:
        // a global `p` is only meaningful for the scan it is paired with.
        let (found, _, _) = scan_with_map(&problem, &config);
        let peak_z = found.peak.map_or(0.0, |candidate| candidate.z);
        let curve: Vec<f32> = (0..GLOBAL_P_STEPS)
            .map(|step| calibration.empirical_global_p(step as f32 * GLOBAL_P_STEP))
            .collect();
        let z_at_3_sigma = if calibration.toys_above_u0 == 0 {
            None
        } else {
            let mut threshold = None;
            let mut z = u0;
            while z <= 6.0 {
                if f64::from(calibration.extrapolated_global_p(z)) <= NOMINAL_3_SIGMA {
                    threshold = Some(z);
                    break;
                }
                z += GLOBAL_P_STEP;
            }
            threshold
        };
        Ok(LeeOutcome {
            peak_z,
            global_p_at_peak: calibration.empirical_global_p(peak_z),
            toys_at_or_above_peak: calibration
                .maxima
                .iter()
                .filter(|&&max| max >= peak_z)
                .count() as u32,
            toys,
            max_toy_z: calibration.maxima.last().copied().unwrap_or(0.0),
            z_at_3_sigma,
            toys_above_u0: calibration.toys_above_u0,
            mean_euler_at_u0: calibration.mean_euler_at_u0,
            euler_stderr: calibration.euler_stderr,
            curve,
        })
    }

    /// `SPRT`: how the evidence for the scan's own peak accumulates, window by
    /// window.
    ///
    /// The alternative is the template the scan scored highest, at the amplitude
    /// it fitted there, so the trace answers "how long until *this claim* is
    /// decided" rather than "how long until any void is found". That is the
    /// question the Timeline asks; a bank-wide trace would be a different stage.
    ///
    /// The counts are split into `windows` by the multinomial conditional, which
    /// is a summary of one dataset rather than a fresh stream: a page that
    /// re-rendered would otherwise redraw a different path from the same data.
    pub fn sprt(
        &self,
        counts_key: &str,
        scales_voxels: &[f32],
        windows: u32,
    ) -> Result<SrtOutcome, CoreError> {
        if !(2..=MAX_SPRT_WINDOWS).contains(&windows) {
            return Err(CoreError::new(
                "windows",
                format!("a trace needs 2..={MAX_SPRT_WINDOWS} exposure windows, got {windows}"),
            ));
        }
        let config = scan_config(scales_voxels, false)?;
        let observation = self.observation(counts_key)?;
        let problem = observation.problem();
        // The alternative is the peak the same scan reports, so the trace and the
        // card it sits under cannot be about different candidates.
        let (found, _, _) = scan_with_map(&problem, &config);
        let peak = found.peak.ok_or_else(|| {
            CoreError::new(
                "no_candidate",
                "the template bank scores no candidate on these counts, so there is no \
                 alternative to test sequentially",
            )
        })?;
        let bank = TemplateBank::new(&observation.system.grid, &config.scales_voxels);
        let alternative = template_alternative(
            &problem,
            &bank,
            usize::from(peak.scale),
            peak.voxel,
            peak.alpha_hat,
        )
        .ok_or_else(|| {
            CoreError::new(
                "no_candidate",
                "the template at the peak removes no opacity, so it is not an alternative",
            )
        })?;

        // Poisson increments given their total are multinomial, so the split is
        // drawn as a sequence of binomials: window `w` gets `Binomial(remaining,
        // 1/(windows - w))` and the last takes what is left. Exact, and
        // independent of the count size rather than one draw per muon.
        let rays = observation.system.ray_count();
        let count = windows as usize;
        let mut increments = vec![vec![0.0f32; rays]; count];
        let mut rng = Philox::new(SPRT_SEED, SPRT_STREAM);
        for (ray, &total) in observation.counts.iter().enumerate() {
            let mut remaining = total.max(0.0) as u64;
            for (window, slot) in increments.iter_mut().enumerate().take(count - 1) {
                let share = 1.0 / (count - window) as f64;
                let drawn = rng.binomial(remaining, share).min(remaining);
                slot[ray] = drawn as f32;
                remaining -= drawn;
            }
            increments[count - 1][ray] = remaining as f32;
        }

        // Both expectations are for the whole dataset, so a window is one divide:
        // re-evaluating the forward model per window would be the same numbers at
        // more cost, and could disagree with the λ the counts were drawn from.
        let window_s = observation.exposure_s / windows as f32;
        let background: Vec<f32> = observation
            .lambda0
            .iter()
            .map(|lambda| lambda / windows as f32)
            .collect();
        let raised: Vec<f32> = alternative
            .iter()
            .map(|lambda| lambda / windows as f32)
            .collect();
        let alternatives: Vec<&[f32]> = vec![raised.as_slice()];
        let boundaries = WaldBoundaries::five_sigma();
        let trace = sequential(
            (0..count).map(|window| Step {
                exposure_s: window_s,
                counts: &increments[window],
                background: &background,
                alternatives: &alternatives,
            }),
            boundaries,
        );
        let crossing = match trace.crossing {
            Crossing::Upper => "upper",
            Crossing::Lower => "lower",
            Crossing::None => "none",
        };
        Ok(SrtOutcome {
            llr: trace.points.iter().map(|point| point.llr).collect(),
            upper: boundaries.upper as f32,
            lower: boundaries.lower as f32,
            stopped_at: trace.stopped_at.map(|index| index as u32),
            crossing,
            window_s,
            windows: trace.points.len() as u32,
            voxel: peak.voxel as u32,
            alpha: peak.alpha_hat,
        })
    }

    /// `DESIGN`: the A9 utility map and greedy placement order for a built scene.
    ///
    /// `scene_key` names a system assembled by `BUILD_SYSTEM`. The candidate ring
    /// and the three-void prior come from `umbra-design` so the choice lives
    /// beside the algorithm and its tests rather than in the façade; the façade
    /// only evaluates the design and marshals its two arrays. `kappa` is the
    /// saturation scale of the concave utility.
    pub fn design(
        &mut self,
        scene_key: &str,
        candidate_count: u32,
        kappa: f32,
    ) -> Result<DesignOutcome, CoreError> {
        if candidate_count == 0 || candidate_count > MAX_DESIGN_CANDIDATES {
            return Err(CoreError::new(
                "candidates",
                format!(
                    "a design needs 1..={MAX_DESIGN_CANDIDATES} candidates, got {candidate_count}"
                ),
            ));
        }
        if !kappa.is_finite() || kappa <= 0.0 {
            return Err(CoreError::new(
                "kappa",
                format!("the utility scale must be finite and positive, got {kappa}"),
            ));
        }
        let stored = self.systems.get(scene_key).ok_or_else(|| {
            CoreError::new(
                "unknown_system",
                format!("no system for key `{scene_key}`: run BUILD_SYSTEM first"),
            )
        })?;
        let scene = stored.scene.to_scene_2d();
        let baseline = stored.scene.density();
        let hypotheses =
            survey_hypotheses(&stored.scene.grid, &baseline, stored.scene.physics.rho_bulk);
        let candidates = edge_candidates(&scene, candidate_count as usize);
        let flux = self.flux.get_or_insert_with(generate_default);
        let design = DesignScene {
            scene: &scene,
            baseline,
            hypotheses,
            flux,
            fidelity: stored.scene.physics.level,
            exposure_s: stored.scene.exposure_s,
            params: stored.scene.forward_params(),
            kappa,
            rule: UtilityRule::Expected,
        };
        // The prior weights are the same ones `plan` maximises, so the per-
        // candidate map is the quantity the greedy order adds up.
        let weights: Vec<f32> = design.hypotheses.iter().map(|h| h.prior_weight).collect();
        let utility = design
            .statistics(&candidates)
            .iter()
            .map(|ts| utility_with(UtilityRule::Expected, &weights, ts, kappa))
            .collect();
        let plan = design.plan(&candidates, candidates.len());
        Ok(DesignOutcome {
            utility,
            greedy_order: plan.picks.into_iter().map(|pick| pick as u32).collect(),
        })
    }

    /// `PSF`: the local point-spread function of one voxel and its coverage rose.
    ///
    /// The Fisher weights are `(∂λ/∂X)² / λ` evaluated on the scene's own field —
    /// the same expression the Laplace precision uses — so the response is about
    /// the forward model the system was built for. The rose is packed as
    /// `[az, zen, weight]` triples, heaviest bin first, which is the shape a
    /// renderer transfers.
    pub fn psf(&mut self, system_key: &str, voxel: u32) -> Result<PsfOutcome, CoreError> {
        let stored = self.systems.get(system_key).ok_or_else(|| {
            CoreError::new(
                "unknown_system",
                format!("no system for key `{system_key}`: run BUILD_SYSTEM first"),
            )
        })?;
        let voxels = stored.system.voxel_count();
        if voxel as usize >= voxels {
            return Err(CoreError::new(
                "voxel",
                format!("voxel {voxel} is outside the {voxels} the grid has"),
            ));
        }
        let density = stored.scene.density();
        let flux = self.flux.get_or_insert_with(generate_default);
        let evaluated = expected_counts(
            &stored.system,
            &density,
            flux,
            stored.scene.physics.level,
            stored.scene.exposure_s,
            &stored.scene.forward_params(),
        );
        let weights: Vec<f32> = evaluated
            .lambda
            .iter()
            .zip(&evaluated.dlambda_dx)
            .map(|(&lambda, &slope)| {
                if lambda > 0.0 {
                    slope * slope / lambda
                } else {
                    0.0
                }
            })
            .collect();
        let mut psf = local_psf(
            &stored.system.l,
            &weights,
            voxel as usize,
            PSF_ITERATIONS,
            PSF_EPSILON,
        );
        // The CSR reports columns only up to the largest index any ray touches;
        // pad to the grid so a renderer always receives one value per voxel.
        psf.resize(voxels, 0.0);
        let rose = coverage_rose(&stored.system, voxel as usize);
        let (az, zen, weight) = rose.to_arrays();
        let mut coverage = Vec::with_capacity(az.len() * 3);
        for ((az, zen), weight) in az.into_iter().zip(zen).zip(weight) {
            coverage.extend_from_slice(&[az, zen, weight]);
        }
        Ok(PsfOutcome { psf, coverage })
    }

    /// Number of systems the core is holding, for the worker's own accounting.
    pub fn system_count(&self) -> usize {
        self.systems.len()
    }
}

/// Runs a solver to its budget or its own convergence, whichever comes first.
fn drive<S: Solver>(mut solver: S, iterations: u32) -> ReconOutcome {
    let control = Control::new(iterations, iterations);
    let mut objective = None;
    let mut taken = 0;
    for _ in 0..iterations {
        let report = solver.step(&control);
        taken += 1;
        if report.objective.is_some() {
            objective = report.objective;
        }
        if report.converged {
            break;
        }
    }
    ReconOutcome {
        density: solver.estimate().to_vec(),
        iterations: taken,
        objective,
    }
}

/// Whether this build can read a clock.
///
/// `wasm32-unknown-unknown` has no implementation of `Instant::now`, so the scan
/// runs untimed there and its durations must not be reported as a measured zero.
#[cfg(target_arch = "wasm32")]
const CLOCK_AVAILABLE: bool = false;

/// The native build has a clock.
#[cfg(not(target_arch = "wasm32"))]
const CLOCK_AVAILABLE: bool = true;

/// A duration in milliseconds, or `-1.0` where this build cannot time itself.
fn millis(duration: std::time::Duration) -> f64 {
    if CLOCK_AVAILABLE {
        duration.as_secs_f64() * 1e3
    } else {
        -1.0
    }
}

/// Rejects a parameter that cannot be a finite, non-negative f32.
fn positive(key: &str, value: f64) -> Result<f32, CoreError> {
    if !value.is_finite() || value < 0.0 {
        return Err(CoreError::new(
            "params",
            format!("`{key}` must be finite and non-negative, got {value}"),
        ));
    }
    Ok(value as f32)
}

/// Rejects a parameter that cannot be a whole number below `max`.
fn integral(key: &str, value: f64, max: u32) -> Result<u32, CoreError> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > f64::from(max) {
        return Err(CoreError::new(
            "params",
            format!("`{key}` must be a whole number in 0..={max}, got {value}"),
        ));
    }
    Ok(value as u32)
}

/// Applies `params` to an A1 configuration, rejecting keys A1 does not have.
fn apply_a1(config: &mut A1Config, params: &BTreeMap<String, f64>) -> Result<(), CoreError> {
    for (key, value) in params {
        match key.as_str() {
            "subsets" => config.subsets = integral(key, *value, 256)?,
            "rhoInit" => config.rho_init = positive(key, *value)?,
            "rhoMax" => config.rho_max = positive(key, *value)?,
            "tolerance" => config.tolerance = positive(key, *value)?,
            "maxBacktracks" => config.max_backtracks = integral(key, *value, 64)?,
            other => {
                return Err(CoreError::new(
                    "params",
                    format!("a1-transmission-em has no parameter `{other}`"),
                ))
            }
        }
    }
    Ok(())
}

/// Applies `params` to an A2 configuration, rejecting keys A2 does not have.
fn apply_a2(config: &mut A2Config, params: &BTreeMap<String, f64>) -> Result<(), CoreError> {
    for (key, value) in params {
        match key.as_str() {
            "beta" => config.beta = positive(key, *value)?,
            "huberEps" => config.huber_eps = positive(key, *value)?,
            "rhoInit" => config.rho_init = positive(key, *value)?,
            "rhoMax" => config.rho_max = positive(key, *value)?,
            "tolerance" => config.tolerance = positive(key, *value)?,
            "maxBacktracks" => config.max_backtracks = integral(key, *value, 64)?,
            "memory" => config.memory = integral(key, *value, 64)? as usize,
            other => {
                return Err(CoreError::new(
                    "params",
                    format!("a2-poisson-map has no parameter `{other}`"),
                ))
            }
        }
    }
    Ok(())
}

fn fidelity_from_id(id: &str) -> Option<Fidelity> {
    match id {
        "L0" => Some(Fidelity::L0),
        "L1" => Some(Fidelity::L1),
        "L2" => Some(Fidelity::L2),
        _ => None,
    }
}

/// The façade a worker holds for its lifetime.
#[wasm_bindgen]
pub struct ComputeCore {
    core: Core,
}

impl Default for ComputeCore {
    fn default() -> Self {
        Self { core: Core::new() }
    }
}

/// `BUILD_SYSTEM` returned across the boundary.
#[wasm_bindgen]
pub struct BuildOutcome {
    system_key: String,
    rows: u32,
    cols: u32,
    nnz: u32,
    grid: Vec<u32>,
}

#[wasm_bindgen]
impl BuildOutcome {
    /// The content key the client supplied.
    #[wasm_bindgen(getter, js_name = systemKey)]
    pub fn system_key(&self) -> String {
        self.system_key.clone()
    }

    /// Ray cells.
    #[wasm_bindgen(getter)]
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// Voxels.
    #[wasm_bindgen(getter)]
    pub fn cols(&self) -> u32 {
        self.cols
    }

    /// Non-zero path lengths.
    #[wasm_bindgen(getter)]
    pub fn nnz(&self) -> u32 {
        self.nnz
    }

    /// Voxels per axis, as a `Uint32Array` of length two.
    #[wasm_bindgen(getter)]
    pub fn grid(&self) -> Vec<u32> {
        self.grid.clone()
    }
}

impl From<BuildSummary> for BuildOutcome {
    fn from(summary: BuildSummary) -> Self {
        Self {
            system_key: summary.system_key,
            rows: summary.rows,
            cols: summary.cols,
            nnz: summary.nnz,
            grid: summary.grid.to_vec(),
        }
    }
}

fn fault(error: CoreError) -> JsValue {
    JsValue::from_str(&error.to_string())
}

#[wasm_bindgen]
impl ComputeCore {
    /// A core with nothing built yet.
    #[wasm_bindgen(constructor)]
    pub fn new() -> ComputeCore {
        ComputeCore::default()
    }

    /// `BUILD_SYSTEM`: `scene_json` is the §8.1 scene document.
    ///
    /// Returns the operator's shape; the operator itself stays in the worker,
    /// where the next task can use it without crossing the boundary again.
    #[wasm_bindgen(js_name = buildSystem)]
    pub fn build_system(
        &mut self,
        system_key: &str,
        scene_json: &str,
    ) -> Result<BuildOutcome, JsValue> {
        self.core
            .build_system(system_key, scene_json)
            .map(BuildOutcome::from)
            .map_err(fault)
    }

    /// `EXPECTED`: `density` is a `Float32Array` of g cm⁻³; the result is λ as a
    /// `Float32Array`, transferred by the worker rather than serialised.
    #[wasm_bindgen(js_name = expected)]
    pub fn expected(
        &mut self,
        system_key: &str,
        expected_key: &str,
        density: &[f32],
        level: Option<String>,
    ) -> Result<Vec<f32>, JsValue> {
        self.core
            .expected(system_key, expected_key, density, level.as_deref())
            .map_err(fault)
    }

    /// The scene's own density field, as a `Float32Array`.
    ///
    /// The caller passes it straight back to `expected`, so the pipeline never
    /// needs a JavaScript rasteriser to disagree with the Rust one.
    #[wasm_bindgen(js_name = sceneDensity)]
    pub fn scene_density(&self, system_key: &str) -> Result<Vec<f32>, JsValue> {
        self.core.scene_density(system_key).map_err(fault)
    }

    /// `SIMULATE`: counts at `exposure_s`, as a `Uint32Array`, stored under
    /// `counts_key` for the `RECON` that fits them.
    #[wasm_bindgen(js_name = simulate)]
    pub fn simulate(
        &mut self,
        counts_key: &str,
        expected_key: &str,
        seed: u64,
        exposure_s: f32,
    ) -> Result<Vec<u32>, JsValue> {
        self.core
            .simulate(counts_key, expected_key, seed, exposure_s)
            .map_err(fault)
    }

    /// `RECON`: runs `solver` over counts, returning the density as a
    /// `Float32Array` the worker transfers.
    ///
    /// The boundary takes no records, so `params` arrives as two arrays in the
    /// same order. A mismatch between them means a bug in the caller, and is
    /// refused rather than zipped to its shorter length.
    #[wasm_bindgen(js_name = recon)]
    pub fn recon(
        &mut self,
        counts_key: &str,
        solver: &str,
        param_names: Vec<String>,
        param_values: Vec<f64>,
        iterations: u32,
    ) -> Result<ReconResult, JsValue> {
        if param_names.len() != param_values.len() {
            return Err(fault(CoreError::new(
                "params",
                format!(
                    "{} parameter names but {} values",
                    param_names.len(),
                    param_values.len()
                ),
            )));
        }
        let params: BTreeMap<String, f64> = param_names.into_iter().zip(param_values).collect();
        self.core
            .recon(counts_key, solver, &params, iterations)
            .map(|outcome| ReconResult {
                density: outcome.density,
                iterations: outcome.iterations,
                objective: outcome.objective,
            })
            .map_err(fault)
    }

    /// `UNCERTAINTY`: the per-voxel Laplace σ map for the last `RECON` on these
    /// counts, as a `Float32Array` the worker transfers.
    ///
    /// A separate task because the map costs one conjugate-gradient solve per
    /// voxel; `NaN` marks a voxel no ray constrains, so the page can say so
    /// instead of drawing a bar with nothing behind it.
    #[wasm_bindgen(js_name = uncertainty)]
    pub fn uncertainty(
        &self,
        counts_key: &str,
        solver: &str,
        replicates: u32,
    ) -> Result<UncertaintyResult, JsValue> {
        self.core
            .uncertainty(counts_key, solver, replicates)
            .map(UncertaintyResult::from)
            .map_err(fault)
    }

    /// `UNCERTAINTY` for a caller that carries the field with the request.
    ///
    /// Needed because a cached `RECON` does not leave its fit in the worker that
    /// answers the next task: the density the page drew crosses with the
    /// question, and `iterations` is the budget that produced it.
    #[wasm_bindgen(js_name = uncertaintyAt)]
    pub fn uncertainty_at(
        &self,
        counts_key: &str,
        solver: &str,
        replicates: u32,
        density: Vec<f32>,
        iterations: u32,
    ) -> Result<UncertaintyResult, JsValue> {
        self.core
            .uncertainty_at(
                counts_key,
                solver,
                replicates,
                Some(&density),
                Some(iterations),
            )
            .map(UncertaintyResult::from)
            .map_err(fault)
    }

    /// `POSTERIOR`: the sampled σ map for stored counts, as three
    /// `Float32Array`s the worker transfers.
    ///
    /// Separate from `UNCERTAINTY` because it is the expensive answer: one HMC
    /// chain at the campaign's budget. The page asks only when the reader asks
    /// it to, and the JavaScript side times the call — `wasm32` has no clock, so
    /// the boundary cannot report a duration it did not read.
    #[wasm_bindgen(js_name = posterior)]
    pub fn posterior(
        &self,
        counts_key: &str,
        steps: u32,
        leapfrogs: u32,
        warmup: u32,
        thin: u32,
    ) -> Result<PosteriorResult, JsValue> {
        self.core
            .posterior(counts_key, steps, leapfrogs, warmup, thin)
            .map(PosteriorResult::from)
            .map_err(fault)
    }

    /// `MCMC`: A7's ellipse posterior for stored counts, as a `Float32Array`
    /// of samples the worker transfers.
    ///
    /// The prior arrives as four arrays of three bounds (`centre_min`,
    /// `centre_max`, `semi_min`, `semi_max`), which the handler flattens from the
    /// payload's `{min, max}` objects. Orientation is fixed axis-aligned and the
    /// out-of-plane parameters are held at zero, so the model is exact for the
    /// slice operator rather than a projection of a 3-D scene.
    #[wasm_bindgen(js_name = mcmc)]
    pub fn mcmc(
        &mut self,
        counts_key: &str,
        centre: Vec<f32>,
        semi: Vec<f32>,
        walkers: u32,
        steps: u32,
    ) -> Result<McmcResult, JsValue> {
        self.core
            .mcmc(counts_key, &centre, &semi, walkers, steps)
            .map(McmcResult::from)
            .map_err(fault)
    }

    /// `SCAN`: the A6 score scan over stored counts, returning the `Z` field as
    /// a `Float32Array` the worker transfers.
    ///
    /// `scales_voxels` are the template radii; `profile_nuisances` refits the
    /// kept candidates with the systematics profiled, which costs a handful of
    /// matvecs and is reported in the result's `Z`.
    #[wasm_bindgen(js_name = scan)]
    pub fn scan(
        &self,
        counts_key: &str,
        scales_voxels: Vec<f32>,
        profile_nuisances: bool,
    ) -> Result<ScanResult, JsValue> {
        self.core
            .scan(counts_key, &scales_voxels, profile_nuisances)
            .map(ScanResult::from)
            .map_err(fault)
    }

    /// `LEE_CALIB`: the global-`p` curve for a scan of stored counts.
    ///
    /// The curve is a `Float32Array` at 0, 0.05, …, 6 sigma, transferred by the
    /// worker. `zAt3Sigma` is `null` when the toys never reached the Euler anchor,
    /// so the page can say so instead of printing an extrapolation with nothing
    /// behind it.
    #[wasm_bindgen(js_name = leeCalib)]
    pub fn lee_calib(
        &self,
        counts_key: &str,
        scales_voxels: Vec<f32>,
        toys: u32,
        u0: f32,
    ) -> Result<LeeResult, JsValue> {
        self.core
            .lee_calib(counts_key, &scales_voxels, toys, u0)
            .map(LeeResult::from)
            .map_err(fault)
    }

    /// The sequential test over stored counts.
    ///
    /// `windows` is how many exposure slices the trace has; the alternative is
    /// the scan's own peak, so the caller sends the bank rather than a candidate.
    #[wasm_bindgen(js_name = sprt)]
    pub fn sprt(
        &self,
        counts_key: &str,
        scales_voxels: &[f32],
        windows: u32,
    ) -> Result<SrtResult, JsValue> {
        self.core
            .sprt(counts_key, scales_voxels, windows)
            .map(SrtResult::from)
            .map_err(fault)
    }

    /// `DESIGN`: the utility map and greedy placement order for a built scene.
    ///
    /// The scene key is the system key assembled by `BUILD_SYSTEM`; candidates
    /// and the void prior are derived deterministically in `umbra-design`.
    #[wasm_bindgen(js_name = design)]
    pub fn design(
        &mut self,
        scene_key: &str,
        candidate_count: u32,
        kappa: f32,
    ) -> Result<DesignResult, JsValue> {
        self.core
            .design(scene_key, candidate_count, kappa)
            .map(DesignResult::from)
            .map_err(fault)
    }

    /// `PSF`: the local point-spread function and coverage rose of one voxel.
    #[wasm_bindgen(js_name = psf)]
    pub fn psf(&mut self, system_key: &str, voxel: u32) -> Result<PsfResult, JsValue> {
        self.core
            .psf(system_key, voxel)
            .map(PsfResult::from)
            .map_err(fault)
    }

    /// `EVENT_MC`: muon tracks as one packed `Float32Array` the worker
    /// transfers, plus the per-cell survivor histogram.
    ///
    /// The buffer's stride is returned rather than assumed by the client, so a
    /// change to the layout is a value the renderer reads instead of a silent
    /// misread of every ninth float.
    #[wasm_bindgen(js_name = eventMc)]
    pub fn event_mc(
        &mut self,
        system_key: &str,
        seed: u64,
        tracks: u32,
    ) -> Result<EventResult, JsValue> {
        self.core
            .event_mc(system_key, seed, tracks)
            .map(EventResult::from)
            .map_err(fault)
    }
}

/// `SPRT` returned across the boundary: the trace, one float per window.
#[wasm_bindgen]
pub struct SrtResult {
    llr: Vec<f32>,
    upper: f32,
    lower: f32,
    stopped_at: Option<u32>,
    crossing: String,
    window_s: f32,
    windows: u32,
    voxel: u32,
    alpha: f32,
}

impl From<SrtOutcome> for SrtResult {
    fn from(outcome: SrtOutcome) -> Self {
        Self {
            llr: outcome.llr,
            upper: outcome.upper,
            lower: outcome.lower,
            stopped_at: outcome.stopped_at,
            crossing: outcome.crossing.to_string(),
            window_s: outcome.window_s,
            windows: outcome.windows,
            voxel: outcome.voxel,
            alpha: outcome.alpha,
        }
    }
}

#[wasm_bindgen]
impl SrtResult {
    /// The cumulative log-likelihood ratio, one entry per window consumed.
    #[wasm_bindgen(getter)]
    pub fn llr(&self) -> Vec<f32> {
        self.llr.clone()
    }

    /// `A`, so a figure can draw the band it was tested against.
    #[wasm_bindgen(getter, js_name = upper)]
    pub fn upper(&self) -> f32 {
        self.upper
    }

    /// `B`.
    #[wasm_bindgen(getter, js_name = lower)]
    pub fn lower(&self) -> f32 {
        self.lower
    }

    /// The crossing window, or `undefined` when the stream never left the band.
    #[wasm_bindgen(getter, js_name = stoppedAt)]
    pub fn stopped_at(&self) -> Option<u32> {
        self.stopped_at
    }

    /// `upper`, `lower` or `none`.
    #[wasm_bindgen(getter)]
    pub fn crossing(&self) -> String {
        self.crossing.clone()
    }

    /// Seconds of exposure per window.
    #[wasm_bindgen(getter, js_name = windowS)]
    pub fn window_s(&self) -> f32 {
        self.window_s
    }

    /// Windows the trace consumed.
    #[wasm_bindgen(getter)]
    pub fn windows(&self) -> u32 {
        self.windows
    }

    /// Template centre the alternative sits at.
    #[wasm_bindgen(getter)]
    pub fn voxel(&self) -> u32 {
        self.voxel
    }

    /// Amplitude the scan fitted there.
    #[wasm_bindgen(getter)]
    pub fn alpha(&self) -> f32 {
        self.alpha
    }
}

/// `DESIGN` returned across the boundary.
#[wasm_bindgen]
pub struct DesignResult {
    utility: Vec<f32>,
    greedy_order: Vec<u32>,
}

impl From<DesignOutcome> for DesignResult {
    fn from(outcome: DesignOutcome) -> Self {
        Self {
            utility: outcome.utility,
            greedy_order: outcome.greedy_order,
        }
    }
}

#[wasm_bindgen]
impl DesignResult {
    /// Asimov utility of each candidate placed alone, as a `Float32Array`.
    #[wasm_bindgen(getter)]
    pub fn utility(&self) -> Vec<f32> {
        self.utility.clone()
    }

    /// All candidate indices, in greedy placement order, as a `Uint32Array`.
    #[wasm_bindgen(getter, js_name = greedyOrder)]
    pub fn greedy_order(&self) -> Vec<u32> {
        self.greedy_order.clone()
    }
}

/// `PSF` returned across the boundary.
#[wasm_bindgen]
pub struct PsfResult {
    psf: Vec<f32>,
    coverage: Vec<f32>,
}

impl From<PsfOutcome> for PsfResult {
    fn from(outcome: PsfOutcome) -> Self {
        Self {
            psf: outcome.psf,
            coverage: outcome.coverage,
        }
    }
}

#[wasm_bindgen]
impl PsfResult {
    /// Local point-spread function, one entry per voxel, as a `Float32Array`.
    #[wasm_bindgen(getter)]
    pub fn psf(&self) -> Vec<f32> {
        self.psf.clone()
    }

    /// Coverage rose packed as `[az, zen, weight]` triples, as a `Float32Array`.
    #[wasm_bindgen(getter)]
    pub fn coverage(&self) -> Vec<f32> {
        self.coverage.clone()
    }
}

/// `EVENT_MC` returned across the boundary.
#[wasm_bindgen]
pub struct EventResult {
    tracks: Vec<f32>,
    counts: Vec<u32>,
    generated: u32,
    survivors: u32,
    stride: u32,
}

#[wasm_bindgen]
impl EventResult {
    /// The packed tracks: `stride` floats each.
    #[wasm_bindgen(getter)]
    pub fn tracks(&self) -> Vec<f32> {
        self.tracks.clone()
    }

    /// Survivors per ray cell, in the operator's row order.
    #[wasm_bindgen(getter)]
    pub fn counts(&self) -> Vec<u32> {
        self.counts.clone()
    }

    /// Muons drawn, before survival.
    #[wasm_bindgen(getter)]
    pub fn generated(&self) -> u32 {
        self.generated
    }

    /// Muons that reached their cell.
    #[wasm_bindgen(getter)]
    pub fn survivors(&self) -> u32 {
        self.survivors
    }

    /// Values per track in `tracks`.
    #[wasm_bindgen(getter)]
    pub fn stride(&self) -> u32 {
        self.stride
    }
}

impl From<Tracks> for EventResult {
    fn from(tracks: Tracks) -> Self {
        let generated = tracks.generated();
        let survivors = tracks.len() as u32;
        let stride = umbra_physics::TRACK_STRIDE as u32;
        let (data, counts) = tracks.to_arrays();
        Self {
            tracks: data,
            counts,
            generated,
            survivors,
            stride,
        }
    }
}

/// `RECON` returned across the boundary.
#[wasm_bindgen]
pub struct ReconResult {
    density: Vec<f32>,
    iterations: u32,
    objective: Option<f64>,
}

#[wasm_bindgen]
impl ReconResult {
    /// Reconstructed density, one entry per voxel, in g cm⁻³.
    #[wasm_bindgen(getter)]
    pub fn density(&self) -> Vec<f32> {
        self.density.clone()
    }

    /// Steps the solver actually took.
    #[wasm_bindgen(getter)]
    pub fn iterations(&self) -> u32 {
        self.iterations
    }

    /// Final objective, absent for a solver that has none.
    #[wasm_bindgen(getter)]
    pub fn objective(&self) -> Option<f64> {
        self.objective
    }
}

/// `POSTERIOR` returned across the boundary.
///
/// Three maps plus the counts that say what to do with them: a voxel whose
/// marginal never moved has σ zero, and `frozen` is how many those are, so a
/// renderer can label them instead of drawing a bar of nothing.
#[wasm_bindgen]
pub struct PosteriorResult {
    sigma: Vec<f32>,
    lower: Vec<f32>,
    upper: Vec<f32>,
    frozen: u32,
    trajectories: u32,
    samples: u32,
}

#[wasm_bindgen]
impl PosteriorResult {
    /// Per-voxel σ of the sampled marginal, in g cm⁻³.
    #[wasm_bindgen(getter)]
    pub fn sigma(&self) -> Vec<f32> {
        self.sigma.clone()
    }

    /// 15.87th percentile of the marginal, per voxel.
    #[wasm_bindgen(getter)]
    pub fn lower(&self) -> Vec<f32> {
        self.lower.clone()
    }

    /// 84.13th percentile of the marginal, per voxel.
    #[wasm_bindgen(getter)]
    pub fn upper(&self) -> Vec<f32> {
        self.upper.clone()
    }

    /// Voxels whose marginal never moved.
    #[wasm_bindgen(getter)]
    pub fn frozen(&self) -> u32 {
        self.frozen
    }

    /// Trajectories run, warmup included.
    #[wasm_bindgen(getter)]
    pub fn trajectories(&self) -> u32 {
        self.trajectories
    }

    /// Draws kept per voxel after thinning.
    #[wasm_bindgen(getter)]
    pub fn samples(&self) -> u32 {
        self.samples
    }
}

impl From<SampledOutcome> for PosteriorResult {
    fn from(outcome: SampledOutcome) -> Self {
        Self {
            sigma: outcome.sigma,
            lower: outcome.lower,
            upper: outcome.upper,
            frozen: outcome.frozen,
            trajectories: outcome.trajectories,
            samples: outcome.samples,
        }
    }
}

/// `UNCERTAINTY` returned across the boundary.
///
/// The bootstrap arrays are empty and `bootstrap_replicates` is zero when the
/// caller asked for the Laplace map only. That is one shape rather than an
/// optional object: three empty `Float32Array`s cross as cheaply as one omitted
/// field, and the handler transfers each buffer it is given.
#[wasm_bindgen]
pub struct UncertaintyResult {
    sigma: Vec<f32>,
    unconstrained: u32,
    converged: bool,
    bootstrap_sigma: Vec<f32>,
    bootstrap_lower: Vec<f32>,
    bootstrap_upper: Vec<f32>,
    bootstrap_replicates: u32,
    bootstrap_ms_per_replicate: f64,
    bootstrap_bias: f32,
    bootstrap_worst_ratio: f32,
}

#[wasm_bindgen]
impl UncertaintyResult {
    /// Per-voxel σ in g cm⁻³; `NaN` where the geometry does not constrain it.
    #[wasm_bindgen(getter)]
    pub fn sigma(&self) -> Vec<f32> {
        self.sigma.clone()
    }

    /// Voxels no ray responds to, so a card can label them rather than draw a
    /// bar the data do not support.
    #[wasm_bindgen(getter)]
    pub fn unconstrained(&self) -> u32 {
        self.unconstrained
    }

    /// Whether the conjugate-gradient diagonal met its tolerance.
    #[wasm_bindgen(getter)]
    pub fn converged(&self) -> bool {
        self.converged
    }

    /// Per-voxel bootstrap σ; empty when no replicates were run.
    #[wasm_bindgen(getter, js_name = bootstrapSigma)]
    pub fn bootstrap_sigma(&self) -> Vec<f32> {
        self.bootstrap_sigma.clone()
    }

    /// 16th percentile of the refits, per voxel; empty without a bootstrap.
    #[wasm_bindgen(getter, js_name = bootstrapLower)]
    pub fn bootstrap_lower(&self) -> Vec<f32> {
        self.bootstrap_lower.clone()
    }

    /// 84th percentile of the refits, per voxel; empty without a bootstrap.
    #[wasm_bindgen(getter, js_name = bootstrapUpper)]
    pub fn bootstrap_upper(&self) -> Vec<f32> {
        self.bootstrap_upper.clone()
    }

    /// Replicates that produced a refit; zero means only the Laplace map ran.
    #[wasm_bindgen(getter, js_name = bootstrapReplicates)]
    pub fn bootstrap_replicates(&self) -> u32 {
        self.bootstrap_replicates
    }

    /// Cost of one replicate in milliseconds, or `-1` where the build is untimed.
    #[wasm_bindgen(getter, js_name = bootstrapMsPerReplicate)]
    pub fn bootstrap_ms_per_replicate(&self) -> f64 {
        self.bootstrap_ms_per_replicate
    }

    /// Mean absolute bias of the refits about the estimate, in g cm⁻³.
    #[wasm_bindgen(getter, js_name = bootstrapBias)]
    pub fn bootstrap_bias(&self) -> f32 {
        self.bootstrap_bias
    }

    /// Largest relative disagreement with the Laplace map; NaN without one.
    #[wasm_bindgen(getter, js_name = bootstrapWorstRatio)]
    pub fn bootstrap_worst_ratio(&self) -> f32 {
        self.bootstrap_worst_ratio
    }
}

impl From<UncertaintyOutcome> for UncertaintyResult {
    fn from(outcome: UncertaintyOutcome) -> Self {
        let bootstrap = outcome.bootstrap.unwrap_or(BootstrapMap {
            sigma: Vec::new(),
            lower: Vec::new(),
            upper: Vec::new(),
            replicates: 0,
            ms_per_replicate: -1.0,
            bias: f32::NAN,
            worst_ratio: f32::NAN,
        });
        Self {
            sigma: outcome.sigma,
            unconstrained: outcome.unconstrained,
            converged: outcome.converged,
            bootstrap_sigma: bootstrap.sigma,
            bootstrap_lower: bootstrap.lower,
            bootstrap_upper: bootstrap.upper,
            bootstrap_replicates: bootstrap.replicates,
            bootstrap_ms_per_replicate: bootstrap.ms_per_replicate,
            bootstrap_bias: bootstrap.bias,
            bootstrap_worst_ratio: bootstrap.worst_ratio,
        }
    }
}

/// `MCMC` returned across the boundary.
///
/// The intervals are flattened as `[min0, max0, min1, max1, ...]` and are `NaN`
/// when the chain failed its gate; `converged` is the field to branch on.
#[wasm_bindgen]
pub struct McmcResult {
    samples: Vec<f32>,
    centre: Vec<f32>,
    semi: Vec<f32>,
    r_hat: f32,
    tau: f32,
    acceptance: f32,
    converged: bool,
    log_evidence: Option<f32>,
    log_bayes_factor: Option<f32>,
}

#[wasm_bindgen]
impl McmcResult {
    /// Post-burn-in samples, nine values each: centre, semi-axes, angles.
    #[wasm_bindgen(getter)]
    pub fn samples(&self) -> Vec<f32> {
        self.samples.clone()
    }

    /// Centre intervals as `[min, max]` per axis, metres.
    #[wasm_bindgen(getter)]
    pub fn centre(&self) -> Vec<f32> {
        self.centre.clone()
    }

    /// Semi-axis intervals as `[min, max]` per axis, metres.
    #[wasm_bindgen(getter)]
    pub fn semi(&self) -> Vec<f32> {
        self.semi.clone()
    }

    #[wasm_bindgen(getter, js_name = rHat)]
    pub fn r_hat(&self) -> f32 {
        self.r_hat
    }

    #[wasm_bindgen(getter)]
    pub fn tau(&self) -> f32 {
        self.tau
    }

    #[wasm_bindgen(getter)]
    pub fn acceptance(&self) -> f32 {
        self.acceptance
    }

    #[wasm_bindgen(getter)]
    pub fn converged(&self) -> bool {
        self.converged
    }

    /// Nested-sampling `ln Z` over the same prior and likelihood.
    #[wasm_bindgen(getter, js_name = logEvidence)]
    pub fn log_evidence(&self) -> Option<f32> {
        self.log_evidence
    }

    /// `ln BF` against no void — a different question from A6's `Z`.
    #[wasm_bindgen(getter, js_name = logBayesFactor)]
    pub fn log_bayes_factor(&self) -> Option<f32> {
        self.log_bayes_factor
    }
}

impl From<McmcOutcome> for McmcResult {
    fn from(outcome: McmcOutcome) -> Self {
        let flatten = |intervals: Option<[Bounds; 3]>| -> Vec<f32> {
            match intervals {
                Some(intervals) => intervals
                    .iter()
                    .flat_map(|bounds| [bounds.min, bounds.max])
                    .collect(),
                None => vec![f32::NAN; 6],
            }
        };
        Self {
            samples: outcome.samples,
            centre: flatten(outcome.centre),
            semi: flatten(outcome.semi),
            r_hat: outcome.r_hat,
            tau: outcome.tau,
            acceptance: outcome.acceptance,
            converged: outcome.converged,
            log_evidence: outcome.log_evidence,
            log_bayes_factor: outcome.log_bayes_factor,
        }
    }
}

/// `SCAN` returned across the boundary.
#[wasm_bindgen]
pub struct ScanResult {
    z: Vec<f32>,
    alpha_hat: Vec<f32>,
    max_z: f32,
    voxel: u32,
    peak_alpha: f32,
    peak_p: f32,
    scales: u32,
    setup_ms: f64,
    correlate_ms: f64,
}

impl From<ScanOutcome> for ScanResult {
    fn from(outcome: ScanOutcome) -> Self {
        Self {
            z: outcome.z,
            alpha_hat: outcome.alpha_hat,
            max_z: outcome.max_z,
            voxel: outcome.voxel,
            peak_alpha: outcome.peak_alpha,
            peak_p: outcome.peak_p,
            scales: outcome.scales,
            setup_ms: outcome.setup_ms,
            correlate_ms: outcome.correlate_ms,
        }
    }
}

#[wasm_bindgen]
impl ScanResult {
    /// `Z` at every voxel, as a `Float32Array`.
    #[wasm_bindgen(getter)]
    pub fn z(&self) -> Vec<f32> {
        self.z.clone()
    }

    /// The amplitude fitted at each voxel's winning scale.
    #[wasm_bindgen(getter, js_name = alphaHat)]
    pub fn alpha_hat(&self) -> Vec<f32> {
        self.alpha_hat.clone()
    }

    /// The largest `Z` in the field.
    #[wasm_bindgen(getter, js_name = maxZ)]
    pub fn max_z(&self) -> f32 {
        self.max_z
    }

    /// Flat voxel index of the peak.
    #[wasm_bindgen(getter)]
    pub fn voxel(&self) -> u32 {
        self.voxel
    }

    /// The amplitude at the peak.
    #[wasm_bindgen(getter, js_name = peakAlpha)]
    pub fn peak_alpha(&self) -> f32 {
        self.peak_alpha
    }

    /// Local one-sided `p` at the peak.
    #[wasm_bindgen(getter, js_name = peakP)]
    pub fn peak_p(&self) -> f32 {
        self.peak_p
    }

    /// Number of template radii the scan ran.
    #[wasm_bindgen(getter)]
    pub fn scales(&self) -> u32 {
        self.scales
    }

    /// Transpose and back projection, in milliseconds.
    #[wasm_bindgen(getter, js_name = setupMs)]
    pub fn setup_ms(&self) -> f64 {
        self.setup_ms
    }

    /// The correlation itself, in milliseconds.
    #[wasm_bindgen(getter, js_name = correlateMs)]
    pub fn correlate_ms(&self) -> f64 {
        self.correlate_ms
    }
}

/// `LEE_CALIB` returned across the boundary.
#[wasm_bindgen]
pub struct LeeResult {
    global_p_values: Vec<f32>,
    peak_z: f32,
    global_p_at_peak: f32,
    toys_at_or_above_peak: u32,
    toys: u32,
    max_toy_z: f32,
    z_at_3_sigma: Option<f32>,
    toys_above_u0: u32,
    mean_euler_at_u0: f32,
    euler_stderr: f32,
}

impl From<LeeOutcome> for LeeResult {
    fn from(outcome: LeeOutcome) -> Self {
        Self {
            global_p_values: outcome.curve,
            peak_z: outcome.peak_z,
            global_p_at_peak: outcome.global_p_at_peak,
            toys_at_or_above_peak: outcome.toys_at_or_above_peak,
            toys: outcome.toys,
            max_toy_z: outcome.max_toy_z,
            z_at_3_sigma: outcome.z_at_3_sigma,
            toys_above_u0: outcome.toys_above_u0,
            mean_euler_at_u0: outcome.mean_euler_at_u0,
            euler_stderr: outcome.euler_stderr,
        }
    }
}

#[wasm_bindgen]
impl LeeResult {
    /// Global `p` at 0, 0.05, …, 6 sigma, as a `Float32Array`.
    #[wasm_bindgen(getter, js_name = globalPValues)]
    pub fn global_p_values(&self) -> Vec<f32> {
        self.global_p_values.clone()
    }

    /// The observed scan's peak, which this curve is about.
    #[wasm_bindgen(getter, js_name = peakZ)]
    pub fn peak_z(&self) -> f32 {
        self.peak_z
    }

    /// Empirical global `p` at that peak.
    #[wasm_bindgen(getter, js_name = globalPAtPeak)]
    pub fn global_p_at_peak(&self) -> f32 {
        self.global_p_at_peak
    }

    /// Toys the peak was matched or beaten by.
    #[wasm_bindgen(getter, js_name = toysAtOrAbovePeak)]
    pub fn toys_at_or_above_peak(&self) -> u32 {
        self.toys_at_or_above_peak
    }

    /// Toys the calibration ran.
    #[wasm_bindgen(getter)]
    pub fn toys(&self) -> u32 {
        self.toys
    }

    /// Mean Euler characteristic at the anchor, for the drawn extrapolation.
    #[wasm_bindgen(getter, js_name = meanEulerAtU0)]
    pub fn mean_euler_at_u0(&self) -> f32 {
        self.mean_euler_at_u0
    }

    /// Standard error of that mean: the width of the anchor's measurement, which
    /// the page draws as a band rather than claiming a normalisation without one.
    #[wasm_bindgen(getter, js_name = eulerStderr)]
    pub fn euler_stderr(&self) -> f32 {
        self.euler_stderr
    }

    /// The largest maximum in the null.
    #[wasm_bindgen(getter, js_name = maxToyZ)]
    pub fn max_toy_z(&self) -> f32 {
        self.max_toy_z
    }

    /// Extrapolated global-3 sigma threshold, or nothing when the anchor never
    /// fired.
    #[wasm_bindgen(getter, js_name = zAt3Sigma)]
    pub fn z_at_3_sigma(&self) -> Option<f32> {
        self.z_at_3_sigma
    }

    /// Toys above the Euler anchor.
    #[wasm_bindgen(getter, js_name = toysAboveU0)]
    pub fn toys_above_u0(&self) -> u32 {
        self.toys_above_u0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbra_core::Grid2;

    /// A small slab in a 16 × 16 grid of 0.5 m voxels, with `detectors`
    /// fan-shaped detectors of `bins` rays each.
    fn scene_json(exposure_s: f32, bins: u32, detectors: usize) -> String {
        let mut heads = Vec::new();
        for detector in 0..detectors {
            let x = -3.0 + detector as f32;
            heads.push(format!(
                r#"{{ "pose": {{ "p": [{x}, -9.0, 0.0], "n": [0, 1, 0] }},
                     "area_m2": 1.0, "eff": 1.0,
                     "bins": {{ "flat": {{ "min": -0.4, "max": 0.4, "bins": {bins} }} }},
                     "sigma_ang_mrad": 0.0, "bg_rate_hz": 0.0 }}"#
            ));
        }
        format!(
            r#"{{
  "schema": "umbra.scene/1",
  "id": "wasm-test",
  "label": "wasm test",
  "schematic": true,
  "units": {{ "length": "m", "density": "g/cm3" }},
  "primitives": [ {{ "kind": "box", "c": [0, 0, 0], "half": [3, 2, 2], "rho": 2.65 }} ],
  "detectors": [{}],
  "exposure_s": {exposure_s},
  "grid": {{ "n": [16, 16], "h_m": 0.5, "origin_m": [-4, -4] }},
  "seed": 7
}}"#,
            heads.join(",")
        )
    }

    fn scene(exposure_s: f32, bins: u32, detectors: usize) -> SceneSpec {
        let text = scene_json(exposure_s, bins, detectors);
        SceneSpec::from_json_str(&text).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn version_handshake_round_trips() {
        assert_eq!(api_version(), API_VERSION);
        assert!(version_matches(API_VERSION));
        assert!(!version_matches("0.0.1"));
    }

    #[test]
    fn worker_pool_is_clamped() {
        assert_eq!(worker_count(1), 1);
        assert_eq!(worker_count(8), 4);
        assert_eq!(worker_count(4), 3);
    }

    #[test]
    fn build_system_reports_the_shape_of_the_operator_it_built() {
        let text = scene_json(100.0, 8, 3);
        let direct = build_system_2d(&scene(100.0, 8, 3).to_scene_2d());
        let mut core = Core::new();
        let summary = core.build_system("sys", &text).expect("build");
        assert_eq!(summary.system_key, "sys");
        assert_eq!(summary.rows as usize, direct.ray_count());
        assert_eq!(summary.cols as usize, direct.voxel_count());
        assert_eq!(summary.nnz as usize, direct.l.indices.len());
        assert_eq!(summary.rows, 24, "three detectors of eight bins");
        assert_eq!(summary.cols, 256);
        assert_eq!(
            summary.grid,
            [16, 16],
            "the layout, not just the voxel count: a renderer needs both"
        );
        assert_eq!(
            summary.grid[0] * summary.grid[1],
            summary.cols,
            "the axes must multiply to the column count"
        );
        assert_eq!(core.system_count(), 1);

        // Building the same key again is idempotent: a content key names one
        // operator.
        let again = core.build_system("sys", &text).expect("rebuild");
        assert_eq!(again, summary);
        assert_eq!(core.system_count(), 1);
    }

    #[test]
    fn expected_matches_a_direct_forward_evaluation() {
        let text = scene_json(1000.0, 8, 2);
        let parsed = scene(1000.0, 8, 2);
        let density = parsed.density();
        let system = build_system_2d(&parsed.to_scene_2d());
        let direct = expected_counts(
            &system,
            &density,
            &generate_default(),
            parsed.physics.level,
            parsed.exposure_s,
            &parsed.forward_params(),
        );

        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let lambda = core
            .expected("sys", "exp", &density, None)
            .expect("expected");
        assert_eq!(
            lambda, direct.lambda,
            "the façade must not alter the physics"
        );
        assert_eq!(lambda.len(), 16);
        assert!(lambda.iter().all(|value| value.is_finite() && *value > 0.0));
    }

    #[test]
    fn a_fidelity_override_changes_the_counts_and_not_the_system() {
        let text = scene_json(1000.0, 4, 1);
        let density = scene(1000.0, 4, 1).density();
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let l0 = core
            .expected("sys", "exp-l0", &density, Some("L0"))
            .expect("L0");
        let l1 = core
            .expected("sys", "exp-l1", &density, Some("L1"))
            .expect("L1");
        assert_ne!(l0, l1, "the level must select a different model");
        assert_eq!(core.system_count(), 1, "the operator is level-independent");
    }

    #[test]
    fn the_scene_density_is_the_one_the_loader_built() {
        let text = scene_json(100.0, 8, 2);
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let density = core.scene_density("sys").expect("density");
        assert_eq!(density, scene(100.0, 8, 2).density());
        assert_eq!(density.len(), 256, "16 x 16 voxels");
        // The slab fills part of the grid; air outside it is a real zero, so a
        // field that is uniformly positive would mean the rasteriser is wrong.
        assert!(
            density.iter().any(|value| *value > 1.0),
            "the slab must be dense"
        );
        assert!(density.contains(&0.0), "air must be zero");
        assert_eq!(
            core.scene_density("nope").expect_err("unknown").code,
            "unknown_system"
        );
    }

    #[test]
    fn counts_carry_the_poisson_scatter_their_mean_claims() {
        // 24 rays at ~10^3 counts each: the total should sit within a few sigma
        // of Σλ. A simulator that returned λ itself, or one with the wrong
        // exposure scaling, fails this immediately.
        let text = scene_json(3600.0, 8, 3);
        let density = scene(3600.0, 8, 3).density();
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let lambda = core
            .expected("sys", "exp", &density, None)
            .expect("expected");
        let expected_total: f64 = lambda.iter().map(|value| f64::from(*value)).sum();
        assert!(
            expected_total > 100.0,
            "the test scene must produce a measurable number of counts, got {expected_total}"
        );

        let counts = core
            .simulate("counts", "exp", 1234, 3600.0)
            .expect("simulate");
        assert_eq!(counts.len(), lambda.len());
        let total: f64 = counts.iter().map(|count| f64::from(*count)).sum();
        let sigma = expected_total.sqrt();
        assert!(
            (total - expected_total).abs() < 4.0 * sigma,
            "total {total} vs expected {expected_total} (sigma {sigma})"
        );
        let distinct: std::collections::HashSet<u32> = counts.iter().copied().collect();
        assert!(
            distinct.len() > 1,
            "counts are identical: no scatter at all"
        );
    }

    #[test]
    fn simulation_is_reproducible_for_a_seed_and_independent_between_seeds() {
        let text = scene_json(3600.0, 8, 3);
        let density = scene(3600.0, 8, 3).density();
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        core.expected("sys", "exp", &density, None)
            .expect("expected");

        let first = core
            .simulate("counts", "exp", 99, 3600.0)
            .expect("simulate");
        let again = core
            .simulate("counts", "exp", 99, 3600.0)
            .expect("simulate");
        assert_eq!(first, again, "the same seed must replay the same dataset");
        let other = core
            .simulate("counts", "exp", 100, 3600.0)
            .expect("simulate");
        assert_ne!(first, other, "a different seed must be a different dataset");
    }

    #[test]
    fn zero_exposure_is_zero_counts_and_the_rate_scales_with_exposure() {
        let text = scene_json(3600.0, 8, 2);
        let density = scene(3600.0, 8, 2).density();
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let lambda = core
            .expected("sys", "exp", &density, None)
            .expect("expected");

        assert_eq!(
            core.simulate("counts", "exp", 5, 0.0).expect("simulate"),
            vec![0; lambda.len()]
        );
        // Half the exposure halves the mean, because the rate is stored per
        // second rather than as counts at the scene's exposure.
        let half = core.simulate("counts", "exp", 5, 1800.0).expect("simulate");
        let full_total: f64 = lambda.iter().map(|value| f64::from(*value)).sum();
        let half_total: f64 = half.iter().map(|count| f64::from(*count)).sum();
        let sigma = (full_total * 0.5).sqrt();
        assert!(
            (half_total - full_total * 0.5).abs() < 4.0 * sigma,
            "half-exposure total {half_total} vs {}",
            full_total * 0.5
        );
    }

    #[test]
    fn a_bad_request_is_a_coded_error_rather_than_a_panic() {
        let mut core = Core::new();
        let missing = core
            .expected("nope", "exp", &[1.0], None)
            .expect_err("unknown system");
        assert_eq!(missing.code, "unknown_system");

        let unknown_expected = core
            .simulate("counts", "nope", 1, 10.0)
            .expect_err("unknown expected");
        assert_eq!(unknown_expected.code, "unknown_expected");

        let text = scene_json(100.0, 2, 1);
        core.build_system("sys", &text).expect("build");
        let short = core
            .expected("sys", "exp", &[2.65, 2.65], None)
            .expect_err("short density");
        assert_eq!(short.code, "density");
        assert!(
            short.message.contains("256 voxels"),
            "message must name the grid: {}",
            short.message
        );

        let level = core
            .expected("sys", "exp", &vec![2.65; 256], Some("L9"))
            .expect_err("unknown fidelity");
        assert_eq!(level.code, "level");

        let negative = core
            .expected("sys", "exp", &vec![2.65; 256], None)
            .and_then(|_| core.simulate("counts", "exp", 1, -1.0))
            .expect_err("negative exposure");
        assert_eq!(negative.code, "exposure");
    }

    #[test]
    fn a_scene_the_loader_rejects_comes_back_as_a_scene_error() {
        let mut core = Core::new();
        // Density in kg/m3 is the classic silent factor of a thousand.
        let text = scene_json(100.0, 2, 1).replace("g/cm3", "kg/m3");
        let error = core.build_system("sys", &text).expect_err("bad units");
        assert_eq!(error.code, "scene");
        assert!(
            error.message.contains("units.density"),
            "the loader's field path must survive: {}",
            error.message
        );
        assert_eq!(core.system_count(), 0, "nothing may be stored");
    }

    #[test]
    fn the_error_display_is_the_code_then_the_message() {
        let error = CoreError::new("density", "3 values but the grid has 256 voxels");
        assert_eq!(
            error.to_string(),
            "density: 3 values but the grid has 256 voxels"
        );
        // The grid in this module's scenes is 16 × 16 of 0.5 m voxels.
        let grid = Grid2::new([16, 16], [-4.0, -4.0], 0.5);
        assert_eq!(grid.cell_count(), 256);
    }

    /// Builds, evaluates, simulates and reconstructs the test scene.
    fn reconstruct(solver: &str, params: &BTreeMap<String, f64>, iterations: u32) -> ReconOutcome {
        let text = scene_json(3600.0, 8, 3);
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let density = core.scene_density("sys").expect("density");
        core.expected("sys", "exp", &density, None)
            .expect("expected");
        core.simulate("counts", "exp", 7, 3600.0).expect("simulate");
        core.recon("counts", solver, params, iterations)
            .expect("recon")
    }

    #[test]
    fn recon_returns_one_density_per_voxel_and_improves_the_fit() {
        let params = BTreeMap::new();
        let outcome = reconstruct("a2-poisson-map", &params, 30);
        assert_eq!(outcome.density.len(), 256, "16 x 16 voxels");
        assert!(
            outcome
                .density
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0 && *value <= 4.0),
            "every density must sit inside the solver's box"
        );
        assert!(
            outcome.iterations > 0 && outcome.iterations <= 30,
            "steps taken: {}",
            outcome.iterations
        );
        // One step and thirty steps on the same data: the longer run has to fit
        // better, which is the only claim here about the answer itself.
        let brief = reconstruct("a2-poisson-map", &params, 1);
        let (long, short) = (
            outcome.objective.expect("A2 reports an objective"),
            brief.objective.expect("A2 reports an objective"),
        );
        assert!(
            long < short,
            "30 steps reached {long}, 1 step reached {short}"
        );
    }

    #[test]
    fn recon_refuses_what_it_cannot_run() {
        let text = scene_json(100.0, 4, 1);
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let params = BTreeMap::new();
        assert_eq!(
            core.recon("nope", "a2-poisson-map", &params, 5)
                .expect_err("unknown counts")
                .code,
            "unknown_counts"
        );

        let density = core.scene_density("sys").expect("density");
        core.expected("sys", "exp", &density, None)
            .expect("expected");
        core.simulate("counts", "exp", 1, 100.0).expect("simulate");
        assert_eq!(
            core.recon("counts", "a9-nope", &params, 5)
                .expect_err("unknown solver")
                .code,
            "unimplemented"
        );
        assert_eq!(
            core.recon("counts", "a2-poisson-map", &params, 0)
                .expect_err("no iterations")
                .code,
            "iterations"
        );
        let typo = BTreeMap::from([("betta".to_string(), 1.0)]);
        assert_eq!(
            core.recon("counts", "a2-poisson-map", &typo, 5)
                .expect_err("unknown parameter")
                .code,
            "params"
        );
        assert_eq!(
            core.recon(
                "counts",
                "a2-poisson-map",
                &BTreeMap::from([("memory".to_string(), 2.5)]),
                5
            )
            .expect_err("fractional memory")
            .code,
            "params",
            "a whole-number parameter must not be truncated"
        );
    }

    /// A core with the test scene built, λ stored and counts drawn from it.
    fn simulated(seed: u64) -> Core {
        let text = scene_json(3600.0, 8, 3);
        let mut core = Core::new();
        core.build_system("sys", &text).expect("build");
        let density = core.scene_density("sys").expect("density");
        core.expected("sys", "exp", &density, None)
            .expect("expected");
        core.simulate("counts", "exp", seed, 3600.0)
            .expect("simulate");
        core
    }

    #[test]
    fn uncertainty_returns_a_map_and_marks_the_voxels_no_ray_sees() {
        let mut core = simulated(7);
        let fit = core
            .recon("counts", "a2-poisson-map", &BTreeMap::new(), 30)
            .expect("recon");
        let map = core
            .uncertainty("counts", "a2-poisson-map", 0)
            .expect("uncertainty");
        assert_eq!(map.sigma.len(), fit.density.len(), "one σ per voxel");
        assert!(
            map.sigma.iter().all(|sigma| sigma.is_nan() || *sigma > 0.0),
            "a constrained voxel has a positive width, an unseen one is NaN"
        );
        let unseen = map.sigma.iter().filter(|sigma| sigma.is_nan()).count() as u32;
        assert_eq!(unseen, map.unconstrained, "the NaN count is reported");
        assert!(unseen < map.sigma.len() as u32, "some voxels are seen");
        assert!(map.converged, "the test scene's diagonal must converge");

        // Asking about a fit that never ran is a coded error, not a panic.
        let fresh = simulated(7);
        assert!(fresh.uncertainty("counts", "a2-poisson-map", 0).is_err());
    }

    #[test]
    fn the_bootstrap_map_crosses_the_boundary_beside_the_laplace_one() {
        let mut core = simulated(7);
        let fit = core
            .recon("counts", "a2-poisson-map", &BTreeMap::new(), 30)
            .expect("recon");
        let laplace = core
            .uncertainty("counts", "a2-poisson-map", 0)
            .expect("laplace");
        assert!(
            laplace.bootstrap.is_none(),
            "no replicates, no empirical map"
        );

        let measured = core
            .uncertainty("counts", "a2-poisson-map", 8)
            .expect("bootstrap");
        let bootstrap = measured.bootstrap.clone().expect("the map was asked for");
        assert_eq!(bootstrap.replicates, 8, "every replicate refit");
        assert_eq!(
            bootstrap.sigma.len(),
            laplace.sigma.len(),
            "one σ per voxel"
        );
        assert_eq!(bootstrap.lower.len(), laplace.sigma.len());
        assert_eq!(bootstrap.upper.len(), laplace.sigma.len());
        assert!(
            bootstrap
                .sigma
                .iter()
                .any(|sigma| sigma.is_finite() && *sigma > 0.0),
            "refits of a Poisson draw move"
        );
        assert!(
            bootstrap.worst_ratio.is_finite() && bootstrap.worst_ratio >= 1.0,
            "the worst ratio is a ratio, got {}",
            bootstrap.worst_ratio
        );
        assert!(
            bootstrap.bias >= 0.0,
            "a mean absolute bias is not negative"
        );

        // The same question twice is the same answer: the seed is the counts key.
        let again = core
            .uncertainty("counts", "a2-poisson-map", 8)
            .expect("bootstrap again");
        let repeated = again.bootstrap.expect("a second bootstrap");
        assert_eq!(
            bootstrap.sigma, repeated.sigma,
            "a content key pins the draws"
        );
        assert_eq!(bootstrap.lower, repeated.lower);
        assert_eq!(bootstrap.upper, repeated.upper);
        // The clock is the one thing allowed to differ between two runs.
        assert!(repeated.ms_per_replicate > 0.0);

        // The same map when the field crosses with the request, which is the
        // path a cached `RECON` forces on the page: no `fits` entry is read.
        let carried = core
            .uncertainty_at(
                "counts",
                "a2-poisson-map",
                8,
                Some(&fit.density),
                Some(fit.iterations),
            )
            .expect("carried bootstrap");
        let carried_map = carried.bootstrap.expect("carried map");
        assert_eq!(carried_map.sigma, bootstrap.sigma);

        assert_eq!(
            core.uncertainty("counts", "a2-poisson-map", MAX_BOOTSTRAP_REPLICATES + 1)
                .expect_err("too many replicates")
                .code,
            "replicates"
        );
    }

    #[test]
    fn the_sequential_trace_crosses_the_boundary_as_one_array() {
        let core = simulated(7);
        let trace = core.sprt("counts", &[1.0, 2.0], 24).expect("a trace");
        assert!(
            trace.windows >= 2 && trace.windows <= 24,
            "the trace consumed {} of 24 windows",
            trace.windows
        );
        assert_eq!(
            trace.llr.len(),
            trace.windows as usize,
            "one LLR per window consumed"
        );
        assert!(
            trace.llr.iter().all(|value| value.is_finite()),
            "a finite ratio or none at all"
        );
        assert!(
            trace.upper > trace.lower,
            "the band has an inside: {} .. {}",
            trace.lower,
            trace.upper
        );
        assert!((trace.window_s - 3600.0 / 24.0).abs() < 1e-3);
        // The alternative is the scan's own peak, so the trace has to name one.
        assert!((trace.voxel as usize) < 256, "voxel {}", trace.voxel);
        assert!((0.0..=1.0).contains(&trace.alpha));

        // A stopped trace ends on the boundary it names and nowhere else: a
        // point inside the band reported as a decision is the one mistake this
        // module exists to avoid.
        match trace.stopped_at {
            Some(index) => {
                assert_eq!(
                    index as usize + 1,
                    trace.windows as usize,
                    "the trace ends at the decision"
                );
                let last = trace.llr[index as usize];
                match trace.crossing {
                    "upper" => assert!(last >= trace.upper, "{last} against A = {}", trace.upper),
                    "lower" => assert!(last <= trace.lower, "{last} against B = {}", trace.lower),
                    other => panic!("a stopped trace crosses {other}"),
                }
            }
            None => assert_eq!(trace.crossing, "none", "undecided is not a crossing"),
        }

        // The counts this trace reads are the scene's own, and they are the same
        // counts the scan saw: a peak outside the field would be a different
        // dataset's answer.
        let scan = core.scan("counts", &[1.0, 2.0], false).expect("scan");
        assert_eq!(
            scan.voxel, trace.voxel,
            "the trace is about the scan's peak"
        );

        // The bounds are coded refusals rather than panics.
        assert_eq!(
            core.sprt("counts", &[1.0], 1)
                .expect_err("one window is not a sequence")
                .code,
            "windows"
        );
        assert_eq!(
            core.sprt("counts", &[1.0], MAX_SPRT_WINDOWS + 1)
                .expect_err("too many windows")
                .code,
            "windows"
        );
        assert_eq!(
            core.sprt("nope", &[1.0, 2.0], 8)
                .expect_err("unknown counts")
                .code,
            "unknown_counts"
        );
    }

    #[test]
    fn the_void_posterior_returns_samples_in_physical_units() {
        let mut core = simulated(7);
        let outcome = core
            .mcmc(
                "counts",
                &[-3.0, -1.5, 0.0, 3.0, 1.5, 0.0],
                &[0.2, 0.2, 1.0, 2.0, 2.0, 1.0],
                20,
                200,
            )
            .expect("mcmc");
        assert!(!outcome.samples.is_empty(), "a run must return samples");
        assert_eq!(outcome.samples.len() % 9, 0, "nine parameters per sample");
        assert!(outcome.r_hat.is_finite() && outcome.r_hat > 0.0);
        assert!(outcome.tau.is_finite());
        assert!((0.0..=1.0).contains(&outcome.acceptance));
        // Native outcome carries one interval per axis; the boundary flattens
        // them, and the test for that lives in `McmcResult`'s conversion.
        assert!(outcome.centre.is_none() || outcome.centre.is_some_and(|c| c.len() == 3));
        assert!(outcome.semi.is_none() || outcome.semi.is_some_and(|s| s.len() == 3));
        assert!(
            outcome.log_evidence.is_some_and(|z| z.is_finite()),
            "the evidence must be a finite number"
        );
        assert!(
            outcome.log_bayes_factor.is_some_and(|b| b.is_finite()),
            "the Bayes factor must be finite when the null is not degenerate"
        );
        // Every sample's semi-axes must stay inside the prior box the caller set.
        for sample in outcome.samples.chunks(9) {
            assert!((0.2..=2.0).contains(&sample[3]), "semi x {}", sample[3]);
            assert!((0.2..=2.0).contains(&sample[4]), "semi y {}", sample[4]);
        }
        // An empty prior is a coded error, not a panic.
        assert!(core
            .mcmc("counts", &[1.0, 1.0, 0.0, 1.0, 1.0, 0.0], &[0.2], 20, 50)
            .is_err());
    }

    #[test]
    fn scan_maps_every_voxel_and_does_not_invent_a_discovery() {
        let core = simulated(7);
        let outcome = core.scan("counts", &[1.0, 2.0], false).expect("scan");
        assert_eq!(outcome.z.len(), 256, "one Z per voxel");
        assert_eq!(outcome.alpha_hat.len(), 256);
        assert!(
            outcome.z.iter().all(|z| z.is_finite()),
            "no NaN in the field"
        );
        assert!(
            outcome.alpha_hat.iter().all(|a| (0.0..=1.0).contains(a)),
            "every amplitude must sit inside the test's bounds"
        );
        assert_eq!(outcome.scales, 2);
        assert!((outcome.voxel as usize) < 256);
        assert!(outcome.setup_ms >= 0.0 && outcome.correlate_ms >= 0.0);
        // The candidate walk and the field walk are two sweeps, and they have to
        // describe the same scan: a peak that is not the field's maximum means
        // one of them is looking at different candidates.
        let field_peak = outcome.z.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert_eq!(outcome.max_z, field_peak);
        // Counts drawn from their own model must not look like a discovery.
        assert!(
            outcome.max_z < 5.0,
            "Poisson noise came back at {}σ",
            outcome.max_z
        );
    }

    #[test]
    fn a_region_with_more_counts_than_its_model_expects_is_detected() {
        let mut core = simulated(7);
        let quiet = core.scan("counts", &[1.0, 2.0], false).expect("quiet scan");

        // A void lets more muons through, so the rays crossing it see more counts
        // than the bulk model predicts. Boosting every ray through the busiest
        // column is a deficit of the reference density along that column, and the
        // one-sided scan has to prefer it to noise.
        let rays: Vec<usize> = {
            let system = &core.systems.get("sys").expect("system").system;
            let mut crossing = [0usize; 16];
            for ray in 0..system.ray_count() {
                for (column, _) in system.l.row(ray) {
                    crossing[column % 16] += 1;
                }
            }
            let busiest = (0..16)
                .max_by_key(|&column| crossing[column])
                .expect("a column");
            (0..system.ray_count())
                .filter(|&ray| system.l.row(ray).any(|(column, _)| column % 16 == busiest))
                .collect()
        };
        assert!(!rays.is_empty(), "the boosted region must be illuminated");
        let stored = core.counts.get_mut("counts").expect("counts");
        for ray in rays {
            stored.counts[ray] = stored.counts[ray].saturating_mul(2).max(1);
        }

        let found = core.scan("counts", &[1.0, 2.0], false).expect("scan");
        assert!(
            found.max_z > quiet.max_z + 3.0,
            "the injected deficit ({:.2}σ) did not stand out from the noise ({:.2}σ)",
            found.max_z,
            quiet.max_z
        );
        assert!(
            found.peak_alpha > 0.2,
            "the peak claims only {} of the density is missing",
            found.peak_alpha
        );
    }

    /// The scene the app ships, end to end through the scan.
    ///
    /// The scenes above are 16 × 16 and built by this module; this one is the
    /// document in the repository, so a failure only the shipped scene triggers
    /// — a 32 × 32 grid, an L1 flux integral, a capsule void — reproduces here
    /// instead of only in the browser.
    #[test]
    fn the_shipped_scene_scans() {
        let text = include_str!("../../../web/src/scenes/default.json");
        let mut core = Core::new();
        core.build_system("sys", text).expect("build");
        let density = core.scene_density("sys").expect("density");
        core.expected("sys", "exp", &density, None)
            .expect("expected");
        core.simulate("counts", "exp", 7, 2_592_000.0)
            .expect("simulate");
        let outcome = core.scan("counts", &[1.0, 2.0], false).expect("scan");
        assert_eq!(outcome.z.len(), 1024, "32 x 32 voxels");
        assert!(outcome.max_z.is_finite());
    }

    #[test]
    fn scan_refuses_what_it_cannot_run() {
        let core = simulated(7);
        assert_eq!(
            core.scan("nope", &[1.0], false)
                .expect_err("unknown counts")
                .code,
            "unknown_counts"
        );
        assert_eq!(
            core.scan("counts", &[], false).expect_err("no scales").code,
            "scales"
        );
        assert_eq!(
            core.scan("counts", &[0.0], false)
                .expect_err("zero radius")
                .code,
            "scales"
        );
        assert_eq!(
            core.scan("counts", &[1.0; 9], false)
                .expect_err("too many scales")
                .code,
            "scales"
        );
    }

    #[test]
    fn lee_calibration_is_deterministic_and_about_the_scan_it_calibrates() {
        let core = simulated(7);
        let scan = core.scan("counts", &[1.0, 2.0], false).expect("scan");
        let first = core
            .lee_calib("counts", &[1.0, 2.0], 64, 2.5)
            .expect("calibration");
        let second = core
            .lee_calib("counts", &[1.0, 2.0], 64, 2.5)
            .expect("second calibration");
        assert_eq!(first, second, "the seed pins the curve");
        assert_eq!(first.curve.len(), GLOBAL_P_STEPS);
        assert!(
            first.curve.iter().all(|p| (0.0..=1.0).contains(p)),
            "a p-value outside [0, 1] is not a p-value"
        );
        assert!(
            first.curve.windows(2).all(|pair| pair[1] <= pair[0]),
            "a global p must not rise with the threshold: {:?}",
            first.curve
        );
        // The calibration is about *this* scan: a peak from a different walk
        // would pair a p-value with the wrong candidate.
        assert_eq!(first.peak_z, scan.max_z);
        assert_eq!(first.toys, 64);
        assert!(first.toys_at_or_above_peak <= first.toys);
        assert!(first.max_toy_z.is_finite());
        // The reported p is the toy count, not a second estimate: half-count over
        // toys plus one is the estimator `empirical_global_p` defines, and a page
        // that printed two numbers disagreeing with each other would be worse than
        // printing one.
        let expected_p =
            (f64::from(first.toys_at_or_above_peak) + 0.5) / (f64::from(first.toys) + 1.0);
        assert!(
            (f64::from(first.global_p_at_peak) - expected_p).abs() < 1e-6,
            "p {} does not match {} toys of {}",
            first.global_p_at_peak,
            first.toys_at_or_above_peak,
            first.toys
        );
    }

    #[test]
    fn lee_calibration_refuses_a_campaign_it_cannot_run() {
        let core = simulated(7);
        assert_eq!(
            core.lee_calib("counts", &[1.0], 0, 2.5)
                .expect_err("no toys")
                .code,
            "toys"
        );
        assert_eq!(
            core.lee_calib("counts", &[1.0], MAX_LEE_TOYS + 1, 2.5)
                .expect_err("too many toys")
                .code,
            "toys"
        );
        assert_eq!(
            core.lee_calib("counts", &[1.0], 16, 0.0)
                .expect_err("bad anchor")
                .code,
            "u0"
        );
        assert_eq!(
            core.lee_calib("nope", &[1.0], 16, 2.5)
                .expect_err("unknown counts")
                .code,
            "unknown_counts"
        );
        assert_eq!(
            core.lee_calib("counts", &[], 16, 2.5)
                .expect_err("no scales")
                .code,
            "scales"
        );
    }

    #[test]
    fn design_returns_one_utility_per_candidate_and_a_full_greedy_order() {
        let mut core = Core::new();
        core.build_system("sys", &scene_json(1000.0, 4, 2))
            .expect("build");
        let first = core.design("sys", 6, 1.0e5).expect("design");
        assert_eq!(first.utility.len(), 6);
        assert!(first
            .utility
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0));
        let mut order = first.greedy_order.clone();
        order.sort_unstable();
        assert_eq!(
            order,
            (0..6u32).collect::<Vec<u32>>(),
            "the order covers every candidate exactly once"
        );
        assert_eq!(
            core.design("sys", 6, 1.0e5).expect("again"),
            first,
            "the same question gets the same answer"
        );
        assert_eq!(
            core.design("nope", 6, 1.0e5)
                .expect_err("unknown system")
                .code,
            "unknown_system"
        );
        assert_eq!(
            core.design("sys", 0, 1.0e5)
                .expect_err("no candidates")
                .code,
            "candidates"
        );
        assert_eq!(
            core.design("sys", MAX_DESIGN_CANDIDATES + 1, 1.0e5)
                .expect_err("too many candidates")
                .code,
            "candidates"
        );
        assert_eq!(
            core.design("sys", 6, 0.0).expect_err("bad scale").code,
            "kappa"
        );
    }

    #[test]
    fn psf_peaks_at_its_own_voxel_and_carries_its_rose() {
        let mut core = Core::new();
        core.build_system("sys", &scene_json(1000.0, 4, 2))
            .expect("build");
        // A voxel the bottom-edge fan crosses inside the slab (row 4, column 3).
        let voxel = 4 * 16 + 3;
        let outcome = core.psf("sys", voxel).expect("psf");
        assert_eq!(outcome.psf.len(), 256);
        let peak = outcome
            .psf
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(index, _)| index)
            .expect("non-empty");
        assert_eq!(peak, voxel as usize, "the response peaks on its own voxel");
        assert!(
            !outcome.coverage.is_empty(),
            "rays cross this voxel, so the rose has bins"
        );
        assert_eq!(outcome.coverage.len() % 3, 0, "az, zen, weight triples");
        assert!(outcome.coverage.iter().all(|value| value.is_finite()));
        assert_eq!(
            core.psf("nope", voxel).expect_err("unknown system").code,
            "unknown_system"
        );
        assert_eq!(
            core.psf("sys", 256).expect_err("out of range").code,
            "voxel"
        );
    }
}
