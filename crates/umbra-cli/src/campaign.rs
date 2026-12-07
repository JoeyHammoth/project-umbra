//! Calibration campaigns: SBC (A11) and the parametric bootstrap (A11).
//!
//! Both commands exist so a calibration claim can be **re-run from a seed**
//! rather than believed from a sentence. They share the scene loader, the
//! solver dispatch and the report format; they differ in what they compare:
//!
//! | Command | Question |
//! |---|---|
//! | `umbra sbc` | Do the engine's posterior intervals contain the truth at the rate they claim? |
//! | `umbra bootstrap` | What is the empirical σ map at a fit, and does it cover? |
//!
//! # What the SBC engine is
//!
//! `--engine a1|a2` selects the *fit*; the posterior around that fit is the
//! Laplace approximation of [`umbra_stats::laplace`] — per-voxel marginal
//! Gaussians at the fitted field. That is deliberate: the result cards report
//! exactly those bars, so what SBC has to check is the pipeline the page
//! actually runs, not a posterior the page never computes. Where the Laplace
//! marginals are wrong, the rank histogram says so, and that is a finding about
//! the product rather than about the harness.
//!
//! A7 has no engine yet (#18), so `--engine a7` is refused with the reason
//! instead of quietly running A2 under another name.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use umbra_core::rng::Philox;
use umbra_forward::expected;
use umbra_forward::scene::SceneSpec;
use umbra_forward::{build_system_2d, System};
use umbra_physics::{generate_default, Fidelity, FluxTable};
use umbra_recon::a1::{A1Config, TransmissionEm};
use umbra_recon::a2::{A2Config, PoissonMap};
use umbra_recon::{tv_curvature, Control, Problem, Solver, Start};
use umbra_stats::bootstrap::{bootstrap_sigma, coverage, wilson};
use umbra_stats::laplace::{poisson_laplace, LaplaceConfig, PoissonProblem, SigmaMap, Uncertainty};
use umbra_stats::posterior::{
    sample as sample_field, sample_from as sample_field_from, split_r_hat, FieldPrior,
    FieldProblem, HmcConfig, SampledSigma,
};
use umbra_stats::sbc::{run as run_sbc, Engine, SbcConfig, SbcReport};

/// The shared default scene.
const DEFAULT_SCENE: &str = "web/src/scenes/default.json";

/// Which fit the campaign drives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    /// A1, transmission EM. L0 only, as the solver itself insists.
    A1,
    /// A2, Poisson MAP with smoothed TV.
    A2,
}

impl Kind {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "a1" => Some(Kind::A1),
            "a2" => Some(Kind::A2),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Kind::A1 => "a1",
            Kind::A2 => "a2",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Kind::A1 => "transmission EM, L0 only",
            Kind::A2 => "Poisson MAP with Huber TV",
        }
    }
}

/// `--name VALUE` as text.
fn text(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

/// `--name VALUE` as a number.
fn number(args: &[String], name: &str) -> Option<f64> {
    text(args, name).and_then(|value| value.trim().parse::<f64>().ok())
}

/// Loads the scene the campaign is about, with a named error.
fn load(scene: &Path) -> Result<SceneSpec, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(scene)?;
    Ok(SceneSpec::from_json_str(&text)?)
}

/// Which engine, or why not.
fn engine(args: &[String]) -> Result<Kind, Box<dyn std::error::Error>> {
    let name = text(args, "--engine").unwrap_or_else(|| "a2".to_string());
    if name == "a7" {
        return Err(
            "engine `a7` does not exist yet: the void model is #18, and this harness will \
             register it when it lands rather than approximate it with A2"
                .into(),
        );
    }
    Kind::parse(&name).ok_or_else(|| {
        format!("unknown engine `{name}`: expected a1, a2 or a7 (a7 is not implemented yet)").into()
    })
}

/// Which curvature the Laplace bars are built from.
///
/// The product reports the majoriser, and the campaign measures it against the
/// exact curvature at the same estimate. Keeping both behind a flag is what
/// makes the difference a measurement rather than a swap: the two maps share
/// one walk over the grid and differ only in which edges carry `β/ε`, so a
/// disagreement in the report is about the prior and nothing else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Prior {
    /// `β/ε` on every edge — what the result card shows today.
    Majoriser,
    /// `β/ε` only where the fitted difference is inside `ε`.
    Exact,
}

impl Prior {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "majoriser" => Some(Prior::Majoriser),
            "exact" => Some(Prior::Exact),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Prior::Majoriser => "majoriser",
            Prior::Exact => "exact",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Prior::Majoriser => "β/ε on every edge (the card's bars)",
            Prior::Exact => "β/ε inside the Huber band, 0 on a jump",
        }
    }
}

/// Which prior curvature, or why not.
fn prior(args: &[String]) -> Result<Prior, Box<dyn std::error::Error>> {
    let name = text(args, "--prior").unwrap_or_else(|| "majoriser".to_string());
    Prior::parse(&name)
        .ok_or_else(|| format!("unknown prior `{name}`: expected majoriser or exact").into())
}

/// One fit of `counts` with the selected solver.
fn fit(kind: Kind, problem: &Problem<'_>, rho_max: f32, max_iters: u32) -> Vec<f32> {
    match kind {
        Kind::A1 => {
            let cfg = A1Config {
                rho_max,
                ..A1Config::default()
            };
            let mut solver = TransmissionEm::init(problem, &cfg, &Start::default());
            let ctl = Control::new(max_iters, max_iters);
            let mut report = solver.step(&ctl);
            while !report.converged && report.iteration < max_iters {
                report = solver.step(&ctl);
            }
            solver.estimate().to_vec()
        }
        Kind::A2 => {
            let cfg = A2Config {
                rho_max,
                ..A2Config::default()
            };
            let mut solver = PoissonMap::init(problem, &cfg, &Start::default());
            let ctl = Control::new(max_iters, max_iters);
            let mut report = solver.step(&ctl);
            while !report.converged && report.iteration < max_iters {
                report = solver.step(&ctl);
            }
            solver.estimate().to_vec()
        }
    }
}

/// Voxels at least one ray can see. The rest cannot be ranked: their posterior
/// is the prior, whatever the prior is, so calling a rank histogram there a
/// calibration check would be testing the harness against itself.
fn observable(system: &System) -> Vec<usize> {
    let mut seen = vec![false; system.voxel_count()];
    for (row, ray) in system.rays.iter().enumerate() {
        if ray.k_scale <= 0.0 {
            continue;
        }
        for (voxel, length) in system.l.row(row) {
            if length > 0.0 {
                seen[voxel] = true;
            }
        }
    }
    seen.iter()
        .enumerate()
        .filter_map(|(index, value)| value.then_some(index))
        .collect()
}

/// A standard normal draw, Box–Muller.
fn normal(rng: &mut Philox) -> f64 {
    let u1 = rng.uniform().max(1e-300);
    let u2 = rng.uniform();
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// The pipeline under test, as an SBC engine: prior over the box, Poisson
/// simulation, and the fit-plus-Laplace posterior the card reports.
struct Pipeline {
    system: System,
    flux: FluxTable,
    fidelity: Fidelity,
    exposure_s: f32,
    params: umbra_forward::expected::ForwardParams,
    kind: Kind,
    prior: Prior,
    posterior: usize,
    inflate: f32,
    rho_max: f32,
    mask: Vec<usize>,
    fits: u64,
}

impl Pipeline {
    /// `mask`-length parameters expanded to a full density field.
    ///
    /// Voxels outside the mask cannot affect a ray, so zero is not a choice the
    /// data can distinguish: it is a fixed value for entries the posterior never
    /// reports.
    fn expand(&self, theta: &[f32]) -> Vec<f32> {
        let mut rho = vec![0.0f32; self.system.voxel_count()];
        for (slot, voxel) in self.mask.iter().enumerate() {
            rho[*voxel] = theta[slot];
        }
        rho
    }

    fn fit_at(&mut self, counts: &[f32]) -> Vec<f32> {
        self.fits += 1;
        let problem = Problem::new(
            &self.system,
            counts,
            &self.flux,
            self.fidelity,
            self.exposure_s,
            self.params,
        );
        fit(self.kind, &problem, self.rho_max, 400)
    }

    /// The error bars the result card would show at `rho`, with the prior the
    /// estimate was produced under.
    ///
    /// The TV curvature is not optional here: at 32 rays on a 1024-voxel grid
    /// the data-only Fisher matrix is singular, the conjugate-gradient solve
    /// diverges to variances of `10²⁸`, and every rank lands at 0.5 — a
    /// calibration report made of one number. The card builds the same prior for
    /// the same reason, so the campaign must too.
    fn sigma_map(&self, rho: &[f32]) -> SigmaMap {
        let counts = vec![0.0f32; self.system.ray_count()];
        let problem = Problem::new(
            &self.system,
            &counts,
            &self.flux,
            self.fidelity,
            self.exposure_s,
            self.params,
        );
        let prior = match self.kind {
            Kind::A2 => {
                let cfg = A2Config::default();
                Some(match self.prior {
                    Prior::Majoriser => {
                        umbra_recon::tv_curvature(&problem, rho, cfg.beta, cfg.huber_eps)
                    }
                    Prior::Exact => {
                        umbra_recon::tv_curvature_at(&problem, rho, cfg.beta, cfg.huber_eps)
                    }
                })
            }
            // No TV term, so no prior curvature: A1's card is the data-only
            // Fisher map, which on a limited-angle scene is singular and will
            // report itself unresolved rather than produce bars.
            Kind::A1 => None,
        };
        let observation = PoissonProblem {
            system: &self.system,
            flux: &self.flux,
            fidelity: self.fidelity,
            exposure_s: self.exposure_s,
            params: self.params,
        };
        poisson_laplace(&observation, rho, prior.as_ref(), &LaplaceConfig::default())
    }
}

impl Engine for Pipeline {
    fn parameter_count(&self) -> usize {
        self.mask.len()
    }

    fn prior(&mut self, rng: &mut Philox) -> Vec<f32> {
        // Uniform on the box every solver already projects onto. A smoother
        // prior would be an assumption the pipeline does not make, and SBC is
        // only meaningful against the prior the engine actually sees.
        (0..self.mask.len())
            .map(|_| (rng.uniform() * f64::from(self.rho_max)) as f32)
            .collect()
    }

    fn simulate(&self, theta: &[f32], rng: &mut Philox) -> Vec<f32> {
        let lambda = expected(
            &self.system,
            &self.expand(theta),
            &self.flux,
            self.fidelity,
            self.exposure_s,
            &self.params,
        )
        .lambda;
        lambda
            .iter()
            .map(|value| rng.poisson(f64::from(*value).max(0.0)) as f32)
            .collect()
    }

    fn posterior(&mut self, _theta: &[f32], data: &[f32], rng: &mut Philox) -> Vec<Vec<f32>> {
        let rho = self.fit_at(data);
        let map = self.sigma_map(&rho);
        if !map.is_converged() {
            // The card's own rule: bars from a solve that missed its tolerance
            // are not error bars. Contributing them would put a plausible rank
            // on a number that has not converged, so the draw is declined and
            // counted instead.
            return Vec::new();
        }
        let mut draws = Vec::with_capacity(self.posterior);
        for _ in 0..self.posterior {
            let mut sample = Vec::with_capacity(self.mask.len());
            for voxel in &self.mask {
                let centre = f64::from(rho[*voxel]);
                let value = match map.at(*voxel) {
                    Uncertainty::Sigma(sigma) => {
                        centre + self.inflate as f64 * f64::from(sigma) * normal(rng)
                    }
                    // A voxel the geometry cannot see has no interval to sample
                    // from, but the mask already excludes it.
                    Uncertainty::Unconstrained => centre,
                };
                sample.push(value as f32);
            }
            draws.push(sample);
        }
        draws
    }

    fn name(&self) -> &str {
        self.kind.id()
    }
}

/// Builds the pipeline for a scene.
fn pipeline(
    spec: &SceneSpec,
    kind: Kind,
    prior: Prior,
    posterior: usize,
    inflate: f32,
) -> Result<Pipeline, Box<dyn std::error::Error>> {
    if kind == Kind::A1 && spec.physics.level != Fidelity::L0 {
        return Err(format!(
            "engine a1 is an L0 method and this scene is {}; use --engine a2 or an L0 scene",
            "not L0"
        )
        .into());
    }
    let system = build_system_2d(&spec.to_scene_2d());
    let mask = observable(&system);
    if mask.is_empty() {
        return Err("no voxel is observable: the scene has no live ray".into());
    }
    let rho_max = A1Config::from_scene(spec).rho_max;
    Ok(Pipeline {
        system,
        flux: generate_default(),
        fidelity: spec.physics.level,
        exposure_s: spec.exposure_s,
        params: spec.forward_params(),
        kind,
        prior,
        posterior,
        inflate,
        rho_max,
        mask,
        fits: 0,
    })
}

/// `umbra sbc`.
pub fn sbc(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let scene_path = text(args, "--scene")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SCENE));
    let spec = load(&scene_path)?;
    let kind = engine(args)?;
    let prior = prior(args)?;
    let config = SbcConfig {
        draws: number(args, "--draws").unwrap_or(500.0) as u32,
        posterior: number(args, "--posterior").unwrap_or(100.0) as u32,
        seed: number(args, "--seed").unwrap_or(7.0) as u64,
        bins: 10,
    };
    let inflate = number(args, "--inflate").unwrap_or(1.0) as f32;
    let report_path = text(args, "--report")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/sbc/report.md"));

    let mut engine = pipeline(&spec, kind, prior, config.posterior as usize, inflate)?;
    let observable = engine.mask.len();
    let start = Instant::now();
    let report = run_sbc(&mut engine, config);
    let elapsed = start.elapsed().as_secs_f64();
    let fits = engine.fits;

    let document = sbc_document(
        &spec,
        &scene_path,
        &report_path,
        kind,
        prior,
        inflate,
        &Run {
            observable,
            fits,
            elapsed,
        },
        &report,
    );
    write(&report_path, &document)?;
    println!(
        "sbc: engine {} draws {} pooled D {:.4} p {:.3e} min p {:.3e} fail {} -> {}",
        kind.id(),
        report.config.draws,
        report.pooled_ks,
        report.pooled_p,
        report.min_p,
        report.failures,
        report_path.display()
    );
    if !report.passed() {
        // A calibration campaign that fails is data, not an infrastructure
        // fault: print the verdict and exit 0 so a recorded run can carry it.
        println!("verdict: FAIL (the ranks are not uniform at p = 0.01)");
    }
    Ok(())
}

/// What the run cost and how much of it was usable.
struct Run {
    observable: usize,
    fits: u64,
    elapsed: f64,
}

#[allow(clippy::too_many_arguments)]
fn sbc_document(
    spec: &SceneSpec,
    scene: &Path,
    report_path: &Path,
    kind: Kind,
    prior: Prior,
    inflate: f32,
    run: &Run,
    report: &SbcReport,
) -> String {
    let Run {
        observable,
        fits,
        elapsed,
    } = *run;
    let mut worst: Vec<_> = report.parameters.iter().collect();
    worst.sort_by(|a, b| a.p.partial_cmp(&b.p).unwrap_or(std::cmp::Ordering::Equal));

    let mut out = String::new();
    out.push_str(&format!("# SBC — {} on `{}`\n\n", kind.id(), spec.id));
    out.push_str(
        "Simulation-based calibration (Talts et al. 2018): draw the truth from the prior, \
         simulate counts, run the engine, and rank the truth among its posterior draws. \
         A calibrated engine gives uniform ranks.\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Scene | `{}` ({}) |\n", spec.id, spec.label));
    out.push_str(&format!(
        "| Grid | {} × {} at {} m |\n",
        spec.grid.n[0], spec.grid.n[1], spec.grid.h_m
    ));
    out.push_str(&format!(
        "| Engine | {} ({}) |\n",
        kind.id(),
        kind.description()
    ));
    out.push_str(&format!(
        "| Prior curvature | {} ({}) |\n",
        prior.id(),
        prior.description()
    ));
    out.push_str(&format!(
        "| Posterior | Laplace marginals at the fit, {} draws |\n",
        report.config.posterior
    ));
    out.push_str(&format!("| Draws | {} |\n", report.config.draws));
    out.push_str(&format!("| Observable voxels | {observable} |\n"));
    out.push_str(&format!("| Seed | `{:#x}` |\n", report.config.seed));
    out.push_str(&format!("| Inflation | {}× |\n", inflate));
    out.push_str(&format!("| Fits | {fits} |\n"));
    out.push_str(&format!(
        "| Runtime | {:.1} s ({:.1} ms/draw) |\n",
        elapsed, report.ms_per_draw
    ));
    out.push_str(&format!(
        "| Declined draws | {} (the Laplace solve did not converge) |\n",
        report.missing
    ));
    out.push_str(&format!(
        "| Pooled KS | D = {:.4}, p = {:.3e} |\n",
        report.pooled_ks, report.pooled_p
    ));
    out.push_str(&format!(
        "| Per-parameter p | median {:.3}, min {:.3}, {} below 0.01 |\n\n",
        report.median_p, report.min_p, report.failures
    ));

    out.push_str("## Rank histograms\n\n");
    out.push_str(
        "Ten bins over `[0, 1)`. Uniform requires the same count in each; the two \
         end bins are where an over-confident engine shows up, and the middle pair \
         is where an under-confident one does.\n\n",
    );
    out.push_str("| Parameter | bins | KS D | p |\n|---|---|---|---|\n");
    for parameter in worst.iter().take(10) {
        out.push_str(&format!(
            "| {} | {:?} | {:.4} | {:.3e} |\n",
            parameter.index, parameter.histogram, parameter.ks, parameter.p
        ));
    }
    out.push_str(&format!(
        "\nThe ten lowest p-values of {}. The gate is the pooled p, not these: a \
         thousand parameters put one below 0.01 about every ten runs even when the \
         engine is correct.\n\n",
        report.parameters.len()
    ));

    out.push_str("## What a decision at 10⁴ draws would cost\n\n");
    let projected = 10_000.0 * report.ms_per_draw / 1000.0;
    out.push_str(&format!(
        "At the measured {:.1} ms/draw, 10⁴ draws take {:.0} s — {:.1} h. That is a CI \
         job rather than a laptop run, which is why this report records the size it \
         actually ran, and why the scheduled campaign runs the spec's size as four \
         shards of 2500 draws — one job each, so no shard outlives a runner — behind \
         `docs/calibration/sbc-recorded.txt`.\n\n",
        report.ms_per_draw,
        projected,
        projected / 3600.0
    ));

    out.push_str("## Verdict\n\n");
    out.push_str(&format!(
        "Pooled KS p = {:.3e} against the 0.01 gate: **{}**.\n\n",
        report.pooled_p,
        if report.passed() { "PASS" } else { "FAIL" }
    ));
    out.push_str(&format!("{}\n", report.verdict_line()));
    out.push_str(&format!(
        "\nReproduced by `cargo run --release -p umbra-cli -- sbc --scene {} --engine {} \
         --prior {} --draws {} --posterior {} --seed {} --inflate {} --report {}`.\n",
        scene.display(),
        kind.id(),
        prior.id(),
        report.config.draws,
        report.config.posterior,
        report.config.seed,
        inflate,
        report_path.display()
    ));
    out
}

/// `umbra bootstrap`.
pub fn bootstrap(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let scene_path = text(args, "--scene")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SCENE));
    let spec = load(&scene_path)?;
    let kind = engine(args)?;
    let prior = prior(args)?;
    let datasets = number(args, "--datasets").unwrap_or(30.0) as u32;
    let replicates = number(args, "--replicates").unwrap_or(40.0) as u32;
    let seed = number(args, "--seed").unwrap_or(7.0) as u64;
    let report_path = text(args, "--report")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/bootstrap/report.md"));

    let mut engine = pipeline(&spec, kind, prior, 0, 1.0)?;
    let truth = spec.density();
    let fisher_map = engine.sigma_map(&truth);
    let sigma_fisher = &fisher_map.sigma;
    let start = Instant::now();

    // Coverage is measured over independent datasets at the same truth, and
    // inside each one over the voxels: one dataset's voxels are correlated by
    // the operator, so the Wilson interval is optimistic in the voxel direction
    // and the table reports both counts rather than only the rate.
    let mut inside = 0u32;
    let mut centred = 0u32;
    let mut width_inside = 0u32;
    let mut width_total = 0u32;
    let mut width_unusable = 0u32;
    let mut total = 0u32;
    let mut unusable = 0u32;
    let mut percentile_inside = 0u32;
    let mut percentile_total = 0u32;
    let mut percentile_unusable = 0u32;
    let mut degenerate = 0u32;
    let mut bias_total = 0.0f64;
    let mut ratios: Vec<f32> = Vec::new();
    // `|ρ̂ − ρ_true| / σ̂` per voxel. The coverage rate is a threshold on this
    // quantity, and throwing the rest of the distribution away is how a report
    // can say "7.5%" for years without saying by how much.
    let mut error_ratios: Vec<f32> = Vec::new();
    let mut ms_per_replicate = 0.0f64;
    let mut replicate_count = 0u32;

    for dataset in 0..datasets {
        let counts = engine.simulate(
            &truth,
            &mut Philox::new(seed, 0xDA_7A_00 + u64::from(dataset)),
        );
        let estimate = engine.fit_at(&counts);
        let problem = PoissonProblem {
            system: &engine.system,
            flux: &engine.flux,
            fidelity: engine.fidelity,
            exposure_s: engine.exposure_s,
            params: engine.params,
        };
        let rho_max = engine.rho_max;
        let map = bootstrap_sigma(
            &problem,
            &estimate,
            replicates,
            seed ^ (u64::from(dataset) << 32),
            |counts: &[f32]| {
                let problem = Problem::new(
                    &engine.system,
                    counts,
                    &engine.flux,
                    engine.fidelity,
                    engine.exposure_s,
                    engine.params,
                );
                fit(kind, &problem, rho_max, 400)
            },
        );
        ms_per_replicate += map.ms_per_replicate;
        replicate_count += 1;
        let measured = coverage(&estimate, &map.sigma, &truth);
        for ((estimate, sigma), truth) in estimate.iter().zip(&map.sigma).zip(&truth) {
            if *sigma > 0.0 && sigma.is_finite() {
                error_ratios.push((estimate - truth).abs() / sigma);
            }
        }
        inside += measured.inside;
        total += measured.total;
        unusable += measured.unusable;
        // The bootstrap's own interval: no Gaussian assumption about the refits,
        // and centred on their median rather than on the fit.
        let percentile = map.percentile_coverage(&truth);
        percentile_inside += percentile.inside;
        percentile_total += percentile.total;
        percentile_unusable += percentile.unusable;
        // A refit that returns the same field every time has no spread at all.
        // Those voxels must not be read as zero-width bars that happen to miss,
        // so they are counted rather than averaged into the rate.
        for sigma in &map.sigma {
            if *sigma > 0.0 && *sigma < 1.0e-6 {
                degenerate += 1;
            }
        }
        // The same intervals, centred on the mean refit instead of the estimate.
        // Coverage against the truth mixes two failures — bars that are too
        // narrow and an estimate that sits off the truth — and splitting them is
        // what says which one the pipeline has.
        let about_mean = coverage(&estimate, &map.sigma, &map.mean);
        centred += about_mean.inside;
        // The same width moved onto the refit mean: coverage of the bars with the
        // bias taken out of the centre, which is the width-only half of the miss.
        let width = map.mean_centred_coverage(&truth);
        width_inside += width.inside;
        width_total += width.total;
        width_unusable += width.unusable;
        for bias in &map.bias {
            bias_total += f64::from(bias.abs());
        }
        for (voxel, sigma) in map.sigma.iter().enumerate() {
            if *sigma > 0.0 {
                if let Uncertainty::Sigma(fisher) = sigma_fisher[voxel] {
                    ratios.push(*sigma / fisher);
                }
            }
        }
    }

    let elapsed = start.elapsed().as_secs_f64();
    let measured = coverage_rate(inside, total);
    let percentile = coverage_rate(percentile_inside, percentile_total);
    let width = coverage_rate(width_inside, width_total);
    let document = bootstrap_document(
        &spec,
        &scene_path,
        &report_path,
        kind,
        datasets,
        replicates,
        seed,
        elapsed,
        ms_per_replicate / f64::from(replicate_count.max(1)),
        &measured,
        prior,
        if total == 0 {
            0.0
        } else {
            f64::from(centred) / f64::from(total)
        },
        if total == 0 {
            0.0
        } else {
            bias_total / f64::from(total)
        },
        unusable,
        &percentile,
        percentile_unusable,
        degenerate,
        &ratios,
        &fisher_map,
        &width,
        width_unusable,
        &error_ratios,
    );
    write(&report_path, &document)?;
    println!(
        "bootstrap: engine {} datasets {} replicates {} coverage {:.3} [{:.3}, {:.3}] -> {}",
        kind.id(),
        datasets,
        replicates,
        measured.0,
        measured.1,
        measured.2,
        report_path.display()
    );
    Ok(())
}

/// 16th/50th/84th percentile of the error-to-σ ratios, and the share above two
/// bars.
///
/// A Gaussian posterior of the right width puts these at 0.500, 0.674 and 1.000
/// (the percentiles of `|Z|`), so the report can compare the measured miss with
/// the distribution it claims rather than only with the 68.27% threshold.
fn error_ratio_quantiles(ratios: &[f32]) -> (f32, f32, f32, f32) {
    if ratios.is_empty() {
        return (f32::NAN, f32::NAN, f32::NAN, 0.0);
    }
    let mut sorted = ratios.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let at = |fraction: f64| {
        let position = (fraction * (sorted.len() - 1) as f64).round() as usize;
        sorted[position.min(sorted.len() - 1)]
    };
    let over_two = sorted.iter().filter(|ratio| **ratio > 2.0).count() as f32 / sorted.len() as f32;
    (at(0.16), at(0.5), at(0.84), over_two)
}

/// The exact posterior's own `r` row, measured in
/// `docs/calibration/posterior-l0.md`.
///
/// This is the reference #108's first criterion is stated against. A Huber–TV
/// prior holds most voxels in long flat runs and leaves a few nearly free, so a
/// voxel's marginal is sharply peaked with heavy tails and `r = |mean − truth| /
/// σ` inherits them: the inner sixth narrows and the upper sixth widens against
/// anything Gaussian. The row is what a correct method on this model produces,
/// so it is what a σ map is asked to reproduce.
const SAMPLED_WIDTH_REFERENCE: [f32; 3] = [0.191, 0.669, 1.370];

/// The half-normal's percentiles: `P(|Z| ≤ z) = 0.16, 0.50, 0.84`.
///
/// This is the row a *Gaussian* posterior of the right width produces. It is
/// kept as the reference the report shows beside the sampled one, so a reader
/// can see how far this model is from Gaussian — not as the criterion, which is
/// the mistake the posterior campaign found in it.
const HALF_NORMAL_WIDTH_REFERENCE: [f32; 3] = [0.500, 0.674, 1.000];

/// Whether an observed `r` row sits within 10% of a reference row.
///
/// The tolerance is wide enough that a 250-replicate sample's own noise does not
/// decide a verdict and narrow enough that a factor-of-two error cannot pass it.
fn width_against(observed: [f32; 3], reference: [f32; 3]) -> bool {
    const TOLERANCE: f32 = 0.10;
    observed
        .iter()
        .zip(reference)
        .all(|(value, target)| value.is_finite() && ((value / target) - 1.0).abs() <= TOLERANCE)
}

/// Whether the row has the shape a Gaussian posterior of the right width would.
///
/// The posterior campaign's diagnostic rather than the criterion: the exact
/// posterior is not Gaussian on this model, and this says by how much instead
/// of pretending the half-normal is a bar the sampler failed.
fn width_criterion(p16: f32, p50: f32, p84: f32) -> bool {
    width_against([p16, p50, p84], HALF_NORMAL_WIDTH_REFERENCE)
}

/// Rate, low and high, kept together so the report cannot quote one without the
/// others.
fn coverage_rate(inside: u32, total: u32) -> (f64, f64, f64) {
    let (low, high) = wilson(inside, total);
    let rate = if total == 0 {
        0.0
    } else {
        f64::from(inside) / f64::from(total)
    };
    (rate, low, high)
}

#[allow(clippy::too_many_arguments)]
fn bootstrap_document(
    spec: &SceneSpec,
    scene: &Path,
    report_path: &Path,
    kind: Kind,
    datasets: u32,
    replicates: u32,
    seed: u64,
    elapsed: f64,
    ms_per_replicate: f64,
    measured: &(f64, f64, f64),
    prior: Prior,
    centred_rate: f64,
    mean_bias: f64,
    unusable: u32,
    percentile: &(f64, f64, f64),
    percentile_unusable: u32,
    degenerate: u32,
    ratios: &[f32],
    fisher: &SigmaMap,
    width: &(f64, f64, f64),
    width_unusable: u32,
    error_ratios: &[f32],
) -> String {
    let constrained = fisher.sigma.iter().filter(|s| s.is_constrained()).count();
    let mut sorted = ratios.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or(f32::NAN);

    let mut out = String::new();
    out.push_str(&format!(
        "# Parametric bootstrap — {} on `{}`\n\n",
        kind.id(),
        spec.id
    ));
    out.push_str(
        "Counts are re-drawn from the fitted `λ̂` and the same solver refits each replicate. \
         The spread of those refits is the empirical σ map; the Laplace map is the local \
         Gaussian answer the cards already show. Where the two disagree is where the \
         approximation is not enough.\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Scene | `{}` ({}) |\n", spec.id, spec.label));
    out.push_str(&format!(
        "| Engine | {} ({}) |\n",
        kind.id(),
        kind.description()
    ));
    out.push_str(&format!(
        "| Prior curvature | {} ({}) |\n",
        prior.id(),
        prior.description()
    ));
    out.push_str(&format!("| Datasets | {datasets} |\n"));
    out.push_str(&format!("| Replicates each | {replicates} |\n"));
    out.push_str(&format!("| Seed | `{:#x}` |\n", seed));
    out.push_str(&format!(
        "| Cost | {:.1} ms/replicate, {:.1} s total |\n",
        ms_per_replicate, elapsed
    ));
    out.push_str(&format!(
        "| Observable voxels | {} of {} |\n",
        constrained,
        fisher.len()
    ));
    out.push_str(&format!(
        "| Fisher solve | {} unresolved, worst residual {:.2e} |\n\n",
        fisher.unresolved, fisher.worst_residual
    ));

    out.push_str("## Coverage at the stated rate\n\n");
    out.push_str(
        "Nominal 68.27%: the fraction of voxels with `|ρ̂ − ρ_true| ≤ σ̂`. Voxels inside \
         one dataset are correlated by the operator, so the Wilson interval is a \
         voxel-count interval and not an independent-sample one — the honest summary is \
         the rate, with the interval read as an indication of how far the count could \
         sit from it.\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Observed | {:.3} |\n", measured.0));
    out.push_str(&format!(
        "| Wilson 95% | [{:.3}, {:.3}] |\n",
        measured.1, measured.2
    ));
    out.push_str(&format!(
        "| Contains 0.6827 | {} |\n",
        if measured.1 <= 0.6827 && 0.6827 <= measured.2 {
            "yes"
        } else {
            "no"
        }
    ));
    out.push_str(&format!("| Voxels with no usable σ | {unusable} |\n"));
    out.push_str(&format!(
        "| Voxels with spread below 1e-6 | {degenerate} |\n\n"
    ));

    out.push_str("## The estimate's bias against its spread\n\n");
    out.push_str(
        "Coverage against the truth measures two things at once: whether the bars are \
         the right width, and whether the estimate sits on the truth at all. This row \
         separates them by asking how often the mean refit lies within one σ of the \
         estimate — `|ρ̂ − mean| ≤ σ̂`, not an interval around the mean. A low value \
         with a low rate above says the *estimate* is biased away from its own refits; \
         a low rate above with a high value here says the spread itself is too narrow.\n\n",
    );

    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!(
        "| Refit mean within one σ of the estimate | {:.3} |\n",
        centred_rate
    ));
    out.push_str(&format!(
        "| Mean absolute bias | {mean_bias:.4} g cm⁻³ |\n\n"
    ));

    out.push_str("### The same width on the refit mean\n\n");
    out.push_str(
        "Moving the identical ±σ width onto the refit mean takes the pipeline's bias out of \
         the centre and leaves only its width. Read together with the table above, this splits \
         the miss into its two halves: a rate near 0.6827 here with a low rate there says the \
         bars are the right size and the estimate's offset is the whole story; a low rate here \
         as well says the width is wrong too, and no re-centring can repair it.\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Observed | {:.3} |\n", width.0));
    out.push_str(&format!(
        "| Wilson 95% | [{:.3}, {:.3}] |\n",
        width.1, width.2
    ));
    out.push_str(&format!(
        "| Contains 0.6827 | {} |\n",
        if width.1 <= 0.6827 && 0.6827 <= width.2 {
            "yes"
        } else {
            "no"
        }
    ));
    out.push_str(&format!(
        "| Voxels with no usable σ | {width_unusable} |\n\n"
    ));

    out.push_str("## The percentile interval\n\n");
    out.push_str(
        "The ±σ table above assumes the refits are Gaussian about their mean. The 16th \
         and 84th percentiles make no such assumption: they are the bootstrap's own \
         68.27% interval, asymmetric wherever the refit distribution is, and centred on \
         the median rather than on the estimate — so they carry the bias the symmetric \
         bars cannot.\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Observed | {:.3} |\n", percentile.0));
    out.push_str(&format!(
        "| Wilson 95% | [{:.3}, {:.3}] |\n",
        percentile.1, percentile.2
    ));
    out.push_str(&format!(
        "| Contains 0.6827 | {} |\n",
        if percentile.1 <= 0.6827 && 0.6827 <= percentile.2 {
            "yes"
        } else {
            "no"
        }
    ));
    out.push_str(&format!(
        "| Voxels with no usable interval | {percentile_unusable} |\n\n"
    ));

    out.push_str("## Bootstrap σ against the Fisher bars\n\n");
    out.push_str(&format!(
        "Median ratio of bootstrap σ to Fisher σ over every covered voxel: **{:.2}×**. \
         A ratio below 1 means the Laplace bars are wider than the refits actually move, \
         which is what a prior does where the data are weak; above 1 means they are too \
         narrow.\n\n",
        median
    ));

    out.push_str("## How far the bars are from covering\n\n");
    let (ratio_16, ratio_50, ratio_84, over_two) = error_ratio_quantiles(error_ratios);
    out.push_str(
        "The rate above is one threshold on `r = |ρ̂ − ρ_true| / σ̂`: a voxel covers when \
         `r ≤ 1`. The rest of that distribution says *how* far from covered it is. The \
         reference is the exact posterior's own row, measured by `umbra posterior` \
         (`docs/calibration/posterior-l0.md`): 0.191 / 0.669 / 1.370. The Gaussian column \
         beside it is what a *Gaussian* posterior of the right width would produce, and it is \
         shown because it is where this criterion began, not because this model has that \
         shape.\n\n",
    );
    out.push_str("| | observed | sampled posterior | Gaussian |\n|---|---|---|---|\n");
    out.push_str(&format!(
        "| 16th percentile | {ratio_16:.2} | {:.3} | {:.3} |\n",
        SAMPLED_WIDTH_REFERENCE[0], HALF_NORMAL_WIDTH_REFERENCE[0]
    ));
    out.push_str(&format!(
        "| 50th percentile | {ratio_50:.2} | {:.3} | {:.3} |\n",
        SAMPLED_WIDTH_REFERENCE[1], HALF_NORMAL_WIDTH_REFERENCE[1]
    ));
    out.push_str(&format!(
        "| 84th percentile | {ratio_84:.2} | {:.3} | {:.3} |\n",
        SAMPLED_WIDTH_REFERENCE[2], HALF_NORMAL_WIDTH_REFERENCE[2]
    ));
    out.push_str(&format!(
        "\n{over_two:.3} of this map's voxels sit above one bar, where the Gaussian \
         reference puts 31.7%.\n\n"
    ));
    out.push_str(&format!(
        "So the bars would need to be **{:.1}×** wider at the median to reproduce the \
         sampled row. That is a measurement of the miss, not a proposed repair: a factor \
         fitted on this campaign's own datasets would make the criterion circular, and #136 \
         already measured that the width is shared by every replicate — which points at \
         the posterior the bars come from rather than at their placement.\n\n",
        if ratio_50.is_finite() {
            f64::from(ratio_50) / f64::from(SAMPLED_WIDTH_REFERENCE[1])
        } else {
            f64::NAN
        }
    ));

    out.push_str("## What a decision would need\n\n");
    out.push_str(&format!(
        "A ±2% decision on the mean spread needs {} replicates per dataset \
         (`1/0.02²`). At {:.1} ms each that is {:.1} min per dataset, and this \
         report's {replicates} replicates give a ±{:.1}% interval on the spread.\n\n",
        umbra_stats::bootstrap::BootstrapSigma::replicates_to_decide(0.02).unwrap_or(0),
        ms_per_replicate,
        ms_per_replicate * 2500.0 / 60_000.0,
        100.0 / (f64::from(replicates).max(1.0)).sqrt()
    ));

    let width_ok = width_against([ratio_16, ratio_50, ratio_84], SAMPLED_WIDTH_REFERENCE);
    out.push_str("## Verdict\n\n");
    out.push_str(&format!(
        "Coverage {:.3} with Wilson [{:.3}, {:.3}]; nominal 0.6827 is {} the interval.\n\n",
        measured.0,
        measured.1,
        measured.2,
        if measured.1 <= 0.6827 && 0.6827 <= measured.2 {
            "inside"
        } else {
            "outside"
        }
    ));
    out.push_str(&format!(
        "<!-- bootstrap-verdict engine={} datasets={} replicates={} coverage={:.4} low={:.4} high={:.4} contains_nominal={} -->\n",
        kind.id(),
        datasets,
        replicates,
        measured.0,
        measured.1,
        measured.2,
        measured.1 <= 0.6827 && 0.6827 <= measured.2
    ));
    // A11's criterion in the form the measurement can support. The rate names a
    // threshold; this names the distribution that threshold is drawn from, which
    // is what a replacement posterior has to reproduce and what the Laplace map
    // gets wrong at both ends as well as in scale.
    out.push_str(&format!(
        "\nThe interval's *shape* is the second criterion, and its reference is the exact \
         posterior's row: the three percentiles of `r` are within 10% of 0.191 / 0.669 / \
         1.370 when a σ map has the width this model's posterior has. This one {}. The half-\
         normal row stays in the table above as the Gaussian reference, because the distance \
         between the two rows is what the sampler measured. The line below is what \
         `tools/width-verdict.sh` reads.\n\n",
        if width_ok { "clears it" } else { "does not" }
    ));
    out.push_str(&format!(
        "<!-- bootstrap-width-verdict engine={} p16={ratio_16:.2} p50={ratio_50:.2} \
         p84={ratio_84:.2} ref=sampled factor={:.2} width_ok={width_ok} -->\n",
        kind.id(),
        if ratio_50.is_finite() {
            f64::from(ratio_50) / f64::from(SAMPLED_WIDTH_REFERENCE[1])
        } else {
            f64::NAN
        }
    ));
    out.push_str(&format!(
        "\nReproduced by `cargo run --release -p umbra-cli -- bootstrap --scene {} \
         --engine {} --prior {} --datasets {datasets} --replicates {replicates} --seed {} \
         --report {}`.\n",
        scene.display(),
        kind.id(),
        prior.id(),
        seed,
        report_path.display()
    ));
    out
}

/// Writes a report, creating its directory.
fn write(path: &Path, document: &str) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, document)?;
    Ok(())
}

/// The report the posterior campaign writes.
#[allow(clippy::too_many_arguments)]
fn posterior_document(
    spec: &SceneSpec,
    scene: &Path,
    report_path: &Path,
    datasets: u32,
    config: &HmcConfig,
    prior: FieldPrior,
    seed: u64,
    elapsed: f64,
    sampled: (f64, f64, f64),
    covered: u32,
    total: u32,
    laplace: (f64, f64, f64),
    laplace_covered: u32,
    laplace_total: u32,
    rhat: f32,
    unmixed: u32,
    frozen: usize,
    acceptances: &[f64],
    observable: usize,
    voxels: usize,
    width: (f64, f64),
    fit: (f64, f64, f64, f64),
    ratio: (f32, f32, f32, f32),
) -> String {
    let nominal = 0.682_7;
    let contains = sampled.1 <= nominal && nominal <= sampled.2;
    // `R̂` compares chains; it cannot see both of them sitting in the same wrong
    // place, which is exactly what a saturating forward model produces. The fit
    // is the second gate: a mean that cannot fit the data as well as the truth
    // did has not found the posterior no matter how well the chains agree.
    let fits = fit.0 - fit.1 < 100.0;
    let mixed = unmixed == 0 && rhat <= 1.1 && fits;
    let acceptance = if acceptances.is_empty() {
        f64::NAN
    } else {
        acceptances.iter().sum::<f64>() / acceptances.len() as f64
    };
    let mut out = String::new();
    out.push_str(&format!("# A posterior over the field — `{}`\n\n", spec.id));
    out.push_str(
        "The Laplace map is the curvature of the posterior at an estimate. This campaign \
         samples the posterior instead — `umbra_stats::posterior`, Hamiltonian Monte Carlo on \
         the same potential A2 minimises — and asks the question #108's first criterion asks: do \
         the 16–84th percentile intervals of each voxel's marginal contain the truth at their \
         stated rate?\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Scene | `{}` ({}) |\n", spec.id, spec.label));
    out.push_str("| Physics | L0 (the forward model whose potential is concave per ray) |\n");
    out.push_str(&format!(
        "| Penalty | Huber–TV, β = {:.0}, ε = {:.3} g cm⁻³, box [0, {:.2}] |\n",
        prior.beta, prior.huber_eps, prior.rho_max
    ));
    out.push_str(&format!(
        "| Sampler | {} trajectories × {} leapfrogs, {} warmup, thin {} |\n",
        config.steps, config.leapfrogs, config.warmup, config.thin
    ));
    out.push_str(&format!("| Datasets | {datasets} |\n"));
    out.push_str(&format!(
        "| Draws per voxel | {} |\n",
        config.steps / config.thin.max(1)
    ));
    out.push_str(&format!("| Seed | `{:#x}` |\n", seed));
    out.push_str(&format!("| Cost | {:.1} s total |\n", elapsed));
    out.push_str(&format!(
        "| Voxels | {observable} observable of {voxels} |\n\n"
    ));

    out.push_str("## Does the chain mix?\n\n");
    out.push_str(
        "Two chains started at half and three quarters of the box, so agreement is evidence \
         about the target rather than about one starting point. Split-`R̂` is Gelman–Rubin \
         over voxels, and the gate is the one A7's ensemble sampler uses.\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Median split-`R̂` | {rhat:.3} |\n"));
    out.push_str(&format!(
        "| Datasets with `R̂` above 1.1 | {unmixed} of {datasets} |\n"
    ));
    out.push_str(&format!(
        "| Voxels with no within-chain spread | {frozen} |\n"
    ));
    out.push_str(&format!("| Mean acceptance | {:.3} |\n\n", acceptance));
    out.push_str("### Is the posterior the right width?\n\n");
    out.push_str(
        "Coverage is the criterion; this row is the diagnosis. `σ` averaged over the \
         observable voxels against the RMS error of the sampled mean says how wide the \
         posterior actually is: a ratio near one is a posterior of the right size (whether \
         or not its intervals happen to cover), below one means the sampled field is \
         narrower than the truth it was fitted to, above one that it is broader.\n\n",
    );
    out.push_str("| | |\n|---|---|\n");
    out.push_str(&format!("| Mean sampled σ | {:.5} g cm⁻³ |\n", width.0));
    out.push_str(&format!("| RMS(mean − truth) | {:.5} g cm⁻³ |\n", width.1));
    out.push_str(&format!(
        "| Poisson NLL at the sampled mean | {:.4} |\n",
        fit.0
    ));
    out.push_str(&format!("| Poisson NLL at the truth | {:.4} |\n", fit.1));
    out.push_str(&format!(
        "| Mean optical depth of the sampled mean | {:.2} |\n",
        fit.2
    ));
    out.push_str(&format!(
        "| Mean optical depth of the truth | {:.2} |\n",
        fit.3
    ));
    out.push_str(&format!(
        "| σ / RMS | {:.3} |\n\n",
        if width.1 > 0.0 {
            width.0 / width.1
        } else {
            f64::NAN
        }
    ));

    let gaussian = width_criterion(ratio.0, ratio.1, ratio.2);
    out.push_str("### The row the criterion is stated against\n\n");
    out.push_str(
        "Each observable voxel contributes `r = |mean − truth| / σ`. This table is the \
         reference #108's first criterion is stated against: the bootstrap's own `r` row is \
         asked to reproduce these three numbers, because they are what a correct posterior on \
         this prior produces. The Gaussian column is the half-normal — what a Gaussian \
         posterior would give — and it is recorded to say by how much this model is not one, \
         not as a bar the sampler failed. The map these numbers describe is \
         `umbra_stats::posterior::SampledSigma` — per-voxel σ and the 16–84th interval read \
         off the chain — and the `sampled-width-verdict` line at the end of this report \
         measures that map against the row below.\n\n",
    );
    out.push_str("| | sampled posterior | Gaussian reference |\n|---|---|---|\n");
    out.push_str(&format!("| 16th of `r` | {:.3} | 0.500 |\n", ratio.0));
    out.push_str(&format!("| 50th of `r` | {:.3} | 0.674 |\n", ratio.1));
    out.push_str(&format!("| 84th of `r` | {:.3} | 1.000 |\n", ratio.2));
    out.push_str(&format!("| Above 2 | {:.4} | 0.0455 |\n\n", ratio.3));
    out.push_str(&format!(
        "All three percentiles within 10% of the Gaussian reference's: **{}**. {}\n\n",
        if gaussian { "yes" } else { "no" },
        if fits {
            "A converged chain sitting this far from Gaussian is the measurement, not a \
             defect: a Huber–TV prior holds most voxels in long flat runs and leaves a few \
             nearly free, so the marginal is sharply peaked with heavy tails, its inner sixth \
             narrows and its upper sixth widens. These three numbers are therefore the \
             criterion's reference, and the bootstrap is asked to reproduce them."
        } else {
            "The chain has not converged, so this row is not a reference yet."
        }
    ));

    out.push_str("## Coverage at the stated rate\n\n");
    out.push_str(
        "The truth is a draw from the *same* prior — made by the same sampler with the data \
         term removed — so this measures the posterior rather than the prior's fit to a \
         hand-written field. Both intervals are measured on the identical datasets, and the \
         Laplace map is evaluated at the sampled mean, which is its best case.\n\n",
    );
    out.push_str("| | sampled posterior | Laplace at the mean |\n|---|---|---|\n");
    out.push_str(&format!(
        "| Coverage | {:.3} | {:.3} |\n",
        sampled.0, laplace.0
    ));
    out.push_str(&format!(
        "| Wilson 95% | [{:.3}, {:.3}] | [{:.3}, {:.3}] |\n",
        sampled.1, sampled.2, laplace.1, laplace.2
    ));
    out.push_str(&format!(
        "| Intervals | {covered} of {total} | {laplace_covered} of {laplace_total} |\n"
    ));
    out.push_str(&format!(
        "| Contains 0.6827 | {} | {} |\n\n",
        if sampled.1 <= nominal && nominal <= sampled.2 {
            "yes"
        } else {
            "no"
        },
        if laplace_total == 0 {
            "no intervals"
        } else if laplace.1 <= nominal && nominal <= laplace.2 {
            "yes"
        } else {
            "no"
        }
    ));

    out.push_str("## Verdict\n\n");
    out.push_str(&format!(
        "Sampled coverage {:.3} with Wilson [{:.3}, {:.3}]{}; median split-`R̂` {rhat:.2} and \
         {} of {datasets} datasets above 1.1.\n\n",
        sampled.0,
        sampled.1,
        sampled.2,
        if contains {
            " — 68.27% is inside it"
        } else {
            " — 68.27% is outside it"
        },
        unmixed
    ));
    out.push_str(&format!(
        "The sampled mean's Poisson NLL differs from the truth's by {:+.1} nats, at mean \
         optical depth {:.2} against the truth's {:.2}. {}\n\n",
        fit.0 - fit.1,
        fit.2,
        fit.3,
        if fits {
            "So the chains agree about the posterior and not merely about their starting \
             point."
        } else {
            "So agreement between the chains is not evidence that either of them found the \
             posterior: they can agree because they share a start, a metric and a valley. \
             That is not hypothetical — at 2 000 trajectories this campaign records `R̂` \
             1.000 with the fit 4 700 nats worse than the truth's, which is why the fit is a \
             gate and not a comment."
        }
    ));
    // The map itself, measured against the row the criterion is stated against.
    // The reference is the recorded constant rather than this run's own numbers,
    // so a sampler or a map that drifted shows up here instead of the run being
    // compared with itself.
    let map_ok = width_against([ratio.0, ratio.1, ratio.2], SAMPLED_WIDTH_REFERENCE);
    out.push_str(&format!(
        "\n<!-- sampled-width-verdict engine=sampled ref=sampled p16={:.3} p50={:.3} \
         p84={:.3} factor={:.2} width_ok={map_ok} -->\n",
        ratio.0,
        ratio.1,
        ratio.2,
        if ratio.1.is_finite() {
            f64::from(ratio.1) / f64::from(SAMPLED_WIDTH_REFERENCE[1])
        } else {
            f64::NAN
        }
    ));
    out.push_str(&format!(
        "<!-- posterior-verdict model=l0 beta={:.0} datasets={} coverage={:.4} low={:.4} high={:.4} contains_nominal={} rhat={:.3} nll_excess={:.1} tau={:.2} tau_truth={:.2} fits={} mixed={} width_p16={:.3} width_p50={:.3} width_p84={:.3} width_ok={} gaussian_ok={} -->\n",
        prior.beta,
        datasets,
        sampled.0,
        sampled.1,
        sampled.2,
        contains,
        rhat,
        fit.0 - fit.1,
        fit.2,
        fit.3,
        fits,
        mixed,
        ratio.0,
        ratio.1,
        ratio.2,
        map_ok,
        gaussian
    ));
    out.push_str(&format!(
        "\nReproduced by `cargo run --release -p umbra-cli -- posterior --scene {} \
         --datasets {datasets} --steps {} --leapfrogs {} --warmup {} --thin {} \
         --beta {:.0} --seed {} --report {}`.\n",
        scene.display(),
        config.steps,
        config.leapfrogs,
        config.warmup,
        config.thin,
        prior.beta,
        seed,
        report_path.display()
    ));
    out
}

/// `umbra posterior`: whether a posterior over the field can be summarised at
/// the rate it claims.
///
/// Three things have to be true before a coverage number means anything, and
/// this command checks them together:
///
/// 1. the chain mixed — split-`R̂` across two chains started far apart;
/// 2. the truth was drawn from the same prior the posterior is built on, so the
///    intervals are not being asked to cover a field the model does not believe
///    in;
/// 3. the Laplace map is measured on the *same* datasets, because the question
///    is whether sampling closes the 8.4%-against-68.27% gap, not whether some
///    other number looks better.
///
/// The physics is L0 throughout. The sampler itself makes no such assumption,
/// but the coverage claim is easier to read when the forward model is the one
/// whose potential is provably concave per ray; L1 adds no principle and its
/// non-concavity would have to be argued rather than shown.
pub fn posterior(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let scene_path = text(args, "--scene")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SCENE));
    let spec = load(&scene_path)?;
    let datasets = number(args, "--datasets").unwrap_or(20.0) as u32;
    let seed = number(args, "--seed").unwrap_or(11.0) as u64;
    let config = HmcConfig {
        steps: number(args, "--steps").unwrap_or(400.0) as u32,
        leapfrogs: number(args, "--leapfrogs").unwrap_or(12.0) as u32,
        warmup: number(args, "--warmup").unwrap_or(200.0) as u32,
        thin: number(args, "--thin").unwrap_or(2.0) as u32,
        target_accept: 0.8,
        start: 2.65,
    };
    let tuning = A2Config::from_scene(&spec);
    let beta = number(args, "--beta").unwrap_or(f64::from(tuning.beta)) as f32;
    let prior = FieldPrior {
        beta,
        huber_eps: tuning.huber_eps,
        rho_max: tuning.rho_max,
    };
    let report_path = text(args, "--report")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/posterior/report.md"));

    let system = build_system_2d(&spec.to_scene_2d());
    let flux = generate_default();
    let fidelity = Fidelity::L0;
    let exposure_s = spec.exposure_s;
    let params = spec.forward_params();
    let voxels = system.voxel_count();
    let mask = observable(&system);
    if mask.is_empty() {
        return Err("no voxel is observable: the scene has no live ray".into());
    }

    let observation = PoissonProblem {
        system: &system,
        flux: &flux,
        fidelity,
        exposure_s,
        params,
    };
    let start = Instant::now();
    let mut covered = 0u32;
    let mut total = 0u32;
    let mut laplace_covered = 0u32;
    let mut laplace_total = 0u32;
    let mut unmixed = 0u32;
    let mut rhats: Vec<f32> = Vec::new();
    let mut acceptances: Vec<f64> = Vec::new();
    let mut frozen = 0usize;
    // Whether the posterior is the right width is a separate question from
    // whether it covers: `σ` averaged over voxels against the RMS error of the
    // mean is the width measured against the truth directly, and a ratio below
    // one says the sampled posterior is narrower than the field it describes.
    let mut sigma_total = 0.0f64;
    let mut squared_error = 0.0f64;
    let mut width_count = 0u32;
    let mut mean_nll = 0.0f64;
    let mut truth_nll = 0.0f64;
    let mut mean_tau = 0.0f64;
    let mut truth_tau = 0.0f64;
    let mut ratios: Vec<f32> = Vec::new();

    for dataset in 0..datasets {
        let prior_problem = FieldProblem {
            system: &system,
            counts: None,
            flux: &flux,
            fidelity,
            exposure_s,
            params,
            prior,
        };
        // The truth is a draw from the prior, made by the same sampler with the
        // data term removed — which is a prior draw, not an approximation of
        // one. Drawing it any other way (a hand-written field, a smoothed
        // random field) would test the prior's fit instead.
        let drawn = sample_field(&prior_problem, config, seed ^ (u64::from(dataset) << 32));
        let truth = drawn.draws
            [(drawn.samples as usize - 1) * voxels..drawn.samples as usize * voxels]
            .to_vec();

        let lambda = expected(&system, &truth, &flux, fidelity, exposure_s, &params).lambda;
        let mut rng = Philox::new(seed, 0xDA_7A_10 + u64::from(dataset));
        let counts: Vec<f32> = lambda
            .iter()
            .map(|value| rng.poisson(f64::from(*value).max(0.0)) as f32)
            .collect();

        let problem = FieldProblem {
            counts: Some(&counts),
            ..prior_problem
        };
        // Two chains from opposite ends of the box: agreement between them is
        // evidence about the target rather than about one starting point.
        let low_start = vec![prior.rho_max * 0.5; voxels];
        let high_start = vec![prior.rho_max * 0.75; voxels];
        let left = sample_field_from(&problem, config, seed ^ 0x1E17, Some(&low_start));
        let right = sample_field_from(&problem, config, seed ^ 0x2E17, Some(&high_start));
        let rhat = split_r_hat(&[&left, &right]);
        rhats.push(rhat.median);
        frozen += rhat.frozen;
        acceptances.push(left.acceptance());
        if !rhat.is_converged() {
            unmixed += 1;
        }

        // The map #108 asks for, built from the chain: coverage and the width
        // row are both read off it, so the campaign measures the object a caller
        // would use rather than a second summary of the same draws.
        let marginal = SampledSigma::from_chain(&left);
        for voxel in &mask {
            total += 1;
            if marginal.covers(*voxel, truth[*voxel]) {
                covered += 1;
            }
        }
        let sigma = &marginal.sigma;
        let sampled_mean = left.mean();
        // Does the chain sit where the data want it to? The Poisson NLL is the
        // test: a sampled field far from the data-consistent region shows a
        // larger NLL than the truth, and that is a mixing failure rather than a
        // posterior that is the wrong width.
        mean_nll += nll_at(&system, &counts, &sampled_mean, &flux, exposure_s, &params);
        truth_nll += nll_at(&system, &counts, &truth, &flux, exposure_s, &params);
        // Optical depth is where this scene stops being benign: the data see a
        // ray through `exp(−τ)`, so once τ is large every ray is opaque and the
        // likelihood has no gradient left to pull the field back down.
        mean_tau += mean_opacity(&system, &sampled_mean);
        truth_tau += mean_opacity(&system, &truth);
        for voxel in &mask {
            sigma_total += f64::from(sigma[*voxel]);
            let error = f64::from(sampled_mean[*voxel] - truth[*voxel]);
            squared_error += error * error;
            width_count += 1;
            // #108's first criterion is a statement about the *shape* of this
            // ratio rather than about coverage: if the marginal is the width it
            // claims, `|mean − truth| / σ` is half-normal whatever the field is.
            if sigma[*voxel] > 0.0 {
                ratios.push((sampled_mean[*voxel] - truth[*voxel]).abs() / sigma[*voxel]);
            }
        }

        // The same data, the same prior, the same field: only the posterior
        // differs. The Laplace map is evaluated at the sampled mean, which is
        // the best case for it.
        let mean = sampled_mean;
        let recon_problem = Problem::new(&system, &counts, &flux, fidelity, exposure_s, params);
        let curvature = tv_curvature(&recon_problem, &mean, beta, tuning.huber_eps);
        let map = poisson_laplace(
            &observation,
            &mean,
            Some(&curvature),
            &LaplaceConfig::default(),
        );
        for voxel in &mask {
            if let Uncertainty::Sigma(sigma) = map.at(*voxel) {
                laplace_total += 1;
                if (mean[*voxel] - truth[*voxel]).abs() <= sigma {
                    laplace_covered += 1;
                }
            }
        }
    }

    let elapsed = start.elapsed().as_secs_f64();
    let (rate, low, high) = coverage_rate(covered, total);
    let (laplace_rate, laplace_low, laplace_high) = coverage_rate(laplace_covered, laplace_total);
    let median_rhat = median_of(&rhats);
    let document = posterior_document(
        &spec,
        &scene_path,
        &report_path,
        datasets,
        &config,
        prior,
        seed,
        elapsed,
        (rate, low, high),
        covered,
        total,
        (laplace_rate, laplace_low, laplace_high),
        laplace_covered,
        laplace_total,
        median_rhat,
        unmixed,
        frozen,
        &acceptances,
        mask.len(),
        voxels,
        if width_count == 0 {
            (f64::NAN, f64::NAN)
        } else {
            (
                sigma_total / f64::from(width_count),
                (squared_error / f64::from(width_count)).sqrt(),
            )
        },
        (
            mean_nll / f64::from(datasets.max(1)),
            truth_nll / f64::from(datasets.max(1)),
            mean_tau / f64::from(datasets.max(1)),
            truth_tau / f64::from(datasets.max(1)),
        ),
        error_ratio_quantiles(&ratios),
    );
    write(&report_path, &document)?;
    println!(
        "posterior: datasets {} coverage {:.3} [{:.3}, {:.3}] laplace {:.3} [{}], median R-hat {:.2}, {:.0} ms/chain -> {}",
        datasets,
        rate,
        low,
        high,
        laplace_rate,
        if laplace_total == 0 {
            "none".to_string()
        } else {
            format!("{laplace_covered}/{laplace_total}")
        },
        median_rhat,
        elapsed * 1000.0 / (f64::from(datasets) * 3.0),
        report_path.display()
    );
    Ok(())
}

/// Poisson NLL of one field against one set of counts, up to `Σ ln y!`.
fn nll_at(
    system: &System,
    counts: &[f32],
    rho: &[f32],
    flux: &FluxTable,
    exposure_s: f32,
    params: &umbra_forward::expected::ForwardParams,
) -> f64 {
    let lambda = expected(system, rho, flux, Fidelity::L0, exposure_s, params).lambda;
    let mut total = 0.0f64;
    for (value, count) in lambda.iter().zip(counts) {
        let value = f64::from(*value).max(1.0e-12);
        total += value - f64::from(*count) * value.ln();
    }
    total
}

/// Mean optical depth the field gives the rays.
fn mean_opacity(system: &System, rho: &[f32]) -> f64 {
    let mut opacity = vec![0.0f32; system.rays.len()];
    system.l.matvec(rho, &mut opacity);
    if opacity.is_empty() {
        return f64::NAN;
    }
    opacity.iter().map(|value| f64::from(*value)).sum::<f64>() / opacity.len() as f64
}

/// Median of a list, or `NaN` when it is empty.
fn median_of(values: &[f32]) -> f32 {
    if values.is_empty() {
        return f32::NAN;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    sorted[sorted.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_criterion_measures_shape_and_not_one_threshold() {
        // The half-normal's own row clears it, as the definition requires.
        assert!(width_criterion(0.500, 0.674, 1.000));
        // Each percentile is checked separately: a map whose median matches
        // while its inner sixth is far too narrow does not pass, which is the
        // miss the Laplace map has (`p16/p50` = 0.30 where the half-normal's is
        // 0.74).
        assert!(!width_criterion(0.300, 0.674, 1.000));
        assert!(!width_criterion(0.500, 0.674, 2.000));
        // Within the 10% band either side, so sample noise does not decide it.
        assert!(width_criterion(0.545, 0.735, 1.095));
        assert!(!width_criterion(0.560, 0.674, 1.000));
        // The recorded Laplace row: wrong at every percentile, and by more than
        // a factor, which is what "the bars are 12× too narrow" means.
        assert!(!width_criterion(2.41, 8.07, 23.85));
        // A map that produced nothing is not a pass.
        assert!(!width_criterion(f32::NAN, f32::NAN, f32::NAN));
    }

    #[test]
    fn the_criterion_uses_the_sampled_row_as_its_reference() {
        // The exact posterior's own row, recorded in
        // `docs/calibration/posterior-l0.md`, is what a σ map is asked to
        // reproduce.
        assert!(width_against(
            SAMPLED_WIDTH_REFERENCE,
            SAMPLED_WIDTH_REFERENCE
        ));
        // The bootstrap along the same row: wrong at every percentile, by
        // 12.6×, 12.1× and 17.4×.
        assert!(!width_against([2.41, 8.07, 23.85], SAMPLED_WIDTH_REFERENCE));
        // The Gaussian row disagrees at the inner and outer sixth — which is
        // the finding, since the two rows cannot both be the criterion.
        assert!(!width_against(
            HALF_NORMAL_WIDTH_REFERENCE,
            SAMPLED_WIDTH_REFERENCE
        ));
    }

    #[test]
    fn error_ratio_quantiles_read_a_known_distribution() {
        // 0.0 to 1.0 in ten steps: the 16th percentile is at 0.2 of the range,
        // the median at 0.5 and the 84th at 0.8, so the helper's index
        // convention is pinned rather than assumed.
        let ratios: Vec<f32> = (0..=10).map(|step| step as f32 / 10.0).collect();
        let (p16, p50, p84, over_two) = error_ratio_quantiles(&ratios);
        assert_eq!((p16, p50, p84), (0.2, 0.5, 0.8));
        assert_eq!(over_two, 0.0);
        assert!(error_ratio_quantiles(&[]).0.is_nan());
    }
}
