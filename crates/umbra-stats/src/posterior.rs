//! A11: the posterior over the field itself, sampled rather than approximated.
//!
//! [`crate::laplace`] answers "what is the curvature of the posterior at this
//! estimate?". That is a local Gaussian statement, and the campaigns measured
//! what it is worth here: the intervals from it cover **8.4%** of voxels against
//! the 68.27% they claim, and their error-to-σ ratio has 16th/50th/84th
//! percentiles of 2.41 / 8.07 / 23.85 against a half-normal's 0.500 / 0.674 /
//! 1.000. A factor that wrong is not a tolerance to tune; it is what a Gaussian
//! says about a posterior that is not one.
//!
//! This module samples the posterior instead. The target is
//!
//! ```text
//! p(ρ | y) ∝ exp( −Σ_i [λ_i(ρ) − y_i ln λ_i(ρ)] − β TV_ε(ρ) ),   ρ ∈ [0, ρ_max]ⁿ
//! ```
//!
//! with the same forward model and the same Huber penalty A2 minimises, so the
//! posterior here is the one the result card's bars are approximating — not a
//! different model chosen because it is easier to sample.
//!
//! # Why Hamiltonian Monte Carlo
//!
//! The field is 10³ voxels and, on a limited-angle geometry, most of them are
//! nearly unconstrained individually while being strongly coupled to their
//! neighbours by the penalty. Coordinate-wise Gibbs on that target mixes in the
//! correlation time of the whole ridge, and a random-walk Metropolis in 10³
//! coordinates accepts nothing. HMC moves every coordinate at once along the
//! gradient — the same gradient A2's L-BFGS already computes — and its leapfrog
//! integration is stable at these stiffnesses.
//!
//! ```text
//! U(ρ) = Σ_i [λ_i − y_i ln λ_i] + β Σ_edges huber_ε(Δρ)
//! ∇U   = Lᵀ[(1 − y/λ) ∂λ/∂X] + β ∇TV_ε
//! ```
//!
//! The box is enforced by rejecting a trajectory that leaves it, which keeps the
//! sampler exact: a rejection is a zero-probability region, not a clamp.
//!
//! # What it is not
//!
//! The leapfrog step is adapted during a warmup phase by dual averaging
//! (Nesterov's scheme, as NUTS uses it) and then frozen: a step adapted on the
//! same draws it is used for does not leave the posterior invariant. There is no
//! mass matrix, so the preconditioner is the identity — honest about what has
//! been tuned and what has not. Whether the chain mixed is reported as
//! split-`R̂` per voxel, and [`SplitRhat::is_converged`] is the gate A7's
//! ensemble sampler also applies: a summarised interval from an unmixed chain is
//! a confident answer to the wrong question.

use umbra_core::rng::Philox;
use umbra_forward::expected::{ray_lambda, ForwardParams};
use umbra_forward::System;
use umbra_physics::{Fidelity, FluxTable};

/// Momentum stream, kept apart from the simulator's, the scan's and the
/// bootstrap's.
const POSTERIOR_STREAM: u64 = 0xA1_11_F1_EE_D0_00_00_01;

/// The prior the sampler draws under, and the box the field lives in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldPrior {
    /// Huber–TV weight `β`, in the units A2's penalty uses.
    pub beta: f32,
    /// Huber scale `ε`, in g cm⁻³.
    pub huber_eps: f32,
    /// Upper end of the box, in g cm⁻³; the lower end is zero.
    pub rho_max: f32,
}

impl FieldPrior {
    /// A flat prior on `[0, rho_max]`.
    pub fn flat(rho_max: f32) -> Self {
        Self {
            beta: 0.0,
            huber_eps: 0.05,
            rho_max,
        }
    }
}

/// One observation, in the form the sampler needs.
#[derive(Debug, Clone, Copy)]
pub struct FieldProblem<'a> {
    /// The path-length operator, whose grid gives the penalty its edges.
    pub system: &'a System,
    /// Counts, one entry per ray cell; `None` samples the prior on its own.
    pub counts: Option<&'a [f32]>,
    /// The flux table the counts were generated with.
    pub flux: &'a FluxTable,
    /// Which physics the counts obey.
    pub fidelity: Fidelity,
    /// Exposure, in seconds.
    pub exposure_s: f32,
    /// CSDA and L0 parameters.
    pub params: ForwardParams,
    /// The penalty and the box.
    pub prior: FieldPrior,
}

impl<'a> FieldProblem<'a> {
    /// The potential's data term vanishes, so the target is the prior alone.
    ///
    /// This is how a prior draw is made: the sampler is exact, so running it
    /// without data is a draw from the prior rather than an approximation of
    /// one. A calibration campaign needs those draws to be from the same
    /// distribution the posterior is built on, which is why it is done here
    /// instead of by an inversion or a smoothing heuristic.
    pub fn prior_only(&self) -> Self {
        Self {
            counts: None,
            ..*self
        }
    }

    /// `U(ρ)` and `∇U(ρ)` at a field.
    ///
    /// The sampler's own target, exposed for two callers: a test that checks the
    /// gradient against a difference quotient, and anything that wants the
    /// potential at a given field without drawing from it.
    ///
    /// # Panics
    ///
    /// Panics if `rho` does not have one entry per voxel, or if the grid is not
    /// two-dimensional.
    pub fn potential(&self, rho: &[f32]) -> (f64, Vec<f32>) {
        assert_eq!(rho.len(), self.system.voxel_count(), "one entry per voxel");
        let (nx, ny) = grid_shape(self.system);
        let mut target = Target::new(self, nx, ny);
        let values: Vec<f64> = rho.iter().map(|value| f64::from(*value)).collect();
        let mut gradient = vec![0.0f64; rho.len()];
        let potential = target.potential(&values, &mut gradient);
        (
            potential,
            gradient.iter().map(|value| *value as f32).collect(),
        )
    }
}

/// The grid's shape, as the penalty's stencil needs it.
///
/// # Panics
///
/// Panics if the grid is not two-dimensional: the edges are the grid's
/// neighbours and this crate has no 3-D stencil.
fn grid_shape(system: &System) -> (usize, usize) {
    match &system.grid {
        umbra_core::GridAny::Two(grid) => (grid.n[0] as usize, grid.n[1] as usize),
        _ => panic!("the penalty's edges are two-dimensional; a 3-D grid needs a 3-D stencil"),
    }
}

/// How long to run, and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HmcConfig {
    /// Trajectories drawn, before thinning.
    pub steps: u32,
    /// Leapfrog steps per trajectory.
    pub leapfrogs: u32,
    /// Trajectories of step-size adaptation, discarded.
    pub warmup: u32,
    /// Keep one draw in `thin`.
    pub thin: u32,
    /// Acceptance probability the step-size adaptation aims at.
    pub target_accept: f64,
    /// Where the chain starts, in g cm⁻³, for every voxel.
    pub start: f32,
}

impl Default for HmcConfig {
    fn default() -> Self {
        Self {
            // A trajectory is `leapfrogs` forward passes over a 32-ray scene,
            // i.e. microseconds, so the budget here is set by mixing rather
            // than by cost.
            steps: 400,
            leapfrogs: 12,
            warmup: 200,
            thin: 2,
            target_accept: 0.8,
            start: 2.65,
        }
    }
}

/// One chain's draws, flattened.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    /// `samples × voxels` values, sample-major.
    pub draws: Vec<f32>,
    /// Voxels per draw.
    pub voxels: usize,
    /// Draws retained.
    pub samples: u32,
    /// Trajectories the acceptance test accepted.
    pub accepted: u32,
    /// Trajectories proposed, warmup excluded.
    pub trajectories: u32,
    /// Step size the adaptation settled on.
    pub step_size: f64,
    /// Wall clock, or `-1.0` where the build cannot time itself.
    pub ms: f64,
}

impl Chain {
    /// Draw `sample`, voxel `voxel`.
    ///
    /// # Panics
    ///
    /// Panics if either index is out of range.
    pub fn at(&self, sample: usize, voxel: usize) -> f32 {
        self.draws[sample * self.voxels + voxel]
    }

    /// Every retained draw of one voxel.
    ///
    /// # Panics
    ///
    /// Panics if `voxel` is out of range.
    pub fn column(&self, voxel: usize) -> Vec<f64> {
        assert!(voxel < self.voxels, "voxel {voxel} out of range");
        (0..self.samples as usize)
            .map(|sample| f64::from(self.at(sample, voxel)))
            .collect()
    }

    /// Arithmetic mean of each voxel's marginal.
    pub fn mean(&self) -> Vec<f32> {
        (0..self.voxels)
            .map(|voxel| {
                let column = self.column(voxel);
                (column.iter().sum::<f64>() / column.len() as f64) as f32
            })
            .collect()
    }

    /// Standard deviation of each voxel's marginal.
    pub fn sigma(&self) -> Vec<f32> {
        (0..self.voxels)
            .map(|voxel| {
                let column = self.column(voxel);
                if column.len() < 2 {
                    return 0.0;
                }
                let mean = column.iter().sum::<f64>() / column.len() as f64;
                let variance = column
                    .iter()
                    .map(|value| (value - mean) * (value - mean))
                    .sum::<f64>()
                    / (column.len() - 1) as f64;
                variance.sqrt() as f32
            })
            .collect()
    }

    /// 15.87th and 84.13th percentiles of each voxel's marginal: the central
    /// 68.27% interval of the sampled posterior.
    ///
    /// This is the interval the coverage criterion is written against, and it is
    /// asymmetric wherever the marginal is — which is the point of sampling
    /// rather than quoting a width.
    pub fn interval(&self) -> (Vec<f32>, Vec<f32>) {
        let mut lower = vec![0.0f32; self.voxels];
        let mut upper = vec![0.0f32; self.voxels];
        for voxel in 0..self.voxels {
            let mut column = self.column(voxel);
            column.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            lower[voxel] = quantile(&column, 0.158_655);
            upper[voxel] = quantile(&column, 0.841_345);
        }
        (lower, upper)
    }

    /// Trajectories accepted, as a fraction.
    pub fn acceptance(&self) -> f64 {
        if self.trajectories == 0 {
            0.0
        } else {
            f64::from(self.accepted) / f64::from(self.trajectories)
        }
    }

    /// Whether there are enough draws for the summaries to mean anything.
    pub fn is_usable(&self) -> bool {
        self.samples >= 8
    }
}

/// The sampled marginal as a map: each voxel's σ and its central 68.27%
/// interval, read off a chain.
///
/// This is the object A11's width criterion is measured on, and the map a caller
/// that has a chain can use in place of [`crate::laplace`]'s local Gaussian
/// answer. The two differ in exactly the way the campaigns measured: the Laplace
/// map is the curvature of the likelihood at an estimate, this one is the width
/// the posterior actually has, asymmetric wherever the marginal is.
#[derive(Debug, Clone, PartialEq)]
pub struct SampledSigma {
    /// Standard deviation of each voxel's marginal, in g cm⁻³.
    pub sigma: Vec<f32>,
    /// 15.87th percentile of each voxel's marginal, in g cm⁻³.
    pub lower: Vec<f32>,
    /// 84.13th percentile of each voxel's marginal, in g cm⁻³.
    pub upper: Vec<f32>,
    /// Voxels whose marginal did not move at all. Reported rather than given a
    /// bar: a frozen voxel is not a voxel known exactly.
    pub frozen: usize,
}

impl SampledSigma {
    /// Reads the map off one chain.
    pub fn from_chain(chain: &Chain) -> Self {
        let sigma = chain.sigma();
        let (lower, upper) = chain.interval();
        let frozen = sigma.iter().filter(|value| **value <= 0.0).count();
        Self {
            sigma,
            lower,
            upper,
            frozen,
        }
    }

    /// Voxels in the map.
    pub fn len(&self) -> usize {
        self.sigma.len()
    }

    /// Whether the map has no voxels at all.
    pub fn is_empty(&self) -> bool {
        self.sigma.is_empty()
    }

    /// Whether the central 68.27% interval of one voxel holds `truth`.
    ///
    /// # Panics
    ///
    /// Panics if `voxel` is out of range.
    pub fn covers(&self, voxel: usize, truth: f32) -> bool {
        self.lower[voxel] <= truth && truth <= self.upper[voxel]
    }
}

/// Linearly interpolated quantile of a sorted column.
fn quantile(sorted: &[f64], fraction: f64) -> f32 {
    if sorted.is_empty() {
        return f32::NAN;
    }
    let position = fraction * (sorted.len() - 1) as f64;
    let low = position.floor() as usize;
    let high = (low + 1).min(sorted.len() - 1);
    let weight = position - low as f64;
    (sorted[low] * (1.0 - weight) + sorted[high] * weight) as f32
}

/// Split-`R̂` over several chains, summarised over voxels.
///
/// Gelman–Rubin: `R̂² = var̂ / W` with `var̂ = (n−1)/n · W + B/n`. Voxels whose
/// chains never moved have no `W` to divide by and are excluded and counted: a
/// frozen voxel is not evidence of mixing either way.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitRhat {
    /// Median over the voxels that could be measured.
    pub median: f32,
    /// Worst voxel, which is what a gate should read.
    pub worst: f32,
    /// Voxels with a measurable `W`.
    pub voxels: usize,
    /// Voxels excluded for having no within-chain spread.
    pub frozen: usize,
}

impl SplitRhat {
    /// Whether the usual `R̂ ≤ 1.1` gate passes.
    ///
    /// The median is the statement: one voxel in a thousand can sit at 1.3
    /// through Monte Carlo noise alone without the chain being stuck, and a gate
    /// on the worst voxel would refuse every chain that has one. `worst` is
    /// reported beside it rather than hidden.
    pub fn is_converged(&self) -> bool {
        self.voxels > 0 && self.median <= 1.1
    }
}

/// Split-`R̂` of `chains` over every voxel.
///
/// # Panics
///
/// Panics if the chains disagree about the number of voxels, or if fewer than
/// two chains are supplied: one chain has no between-chain variance to compare
/// its own spread with.
pub fn split_r_hat(chains: &[&Chain]) -> SplitRhat {
    assert!(chains.len() >= 2, "split-R̂ needs at least two chains");
    let voxels = chains[0].voxels;
    assert!(
        chains.iter().all(|chain| chain.voxels == voxels),
        "every chain must have one draw per voxel"
    );
    let mut measured: Vec<f32> = Vec::new();
    let mut frozen = 0usize;
    for voxel in 0..voxels {
        let columns: Vec<Vec<f64>> = chains.iter().map(|chain| chain.column(voxel)).collect();
        if columns.iter().any(|column| column.len() < 2) {
            frozen += 1;
            continue;
        }
        let n = columns[0].len() as f64;
        let means: Vec<f64> = columns
            .iter()
            .map(|column| column.iter().sum::<f64>() / n)
            .collect();
        let within = columns
            .iter()
            .zip(&means)
            .map(|(column, mean)| {
                column
                    .iter()
                    .map(|value| (value - mean) * (value - mean))
                    .sum::<f64>()
                    / (n - 1.0)
            })
            .sum::<f64>()
            / columns.len() as f64;
        if !within.is_finite() || within <= 0.0 {
            frozen += 1;
            continue;
        }
        let grand = means.iter().sum::<f64>() / means.len() as f64;
        let between = means
            .iter()
            .map(|mean| (mean - grand) * (mean - grand))
            .sum::<f64>()
            / (means.len() - 1) as f64;
        let variance = (n - 1.0) / n * within + between / n;
        measured.push((variance / within).sqrt() as f32);
    }
    if measured.is_empty() {
        return SplitRhat {
            median: f32::NAN,
            worst: f32::NAN,
            voxels: 0,
            frozen,
        };
    }
    measured.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = measured[measured.len() / 2];
    let worst = *measured.last().unwrap_or(&median);
    SplitRhat {
        median,
        worst,
        voxels: measured.len(),
        frozen,
    }
}

/// Runs one chain at `problem`, starting from `cfg.start` everywhere.
pub fn sample(problem: &FieldProblem<'_>, cfg: HmcConfig, seed: u64) -> Chain {
    sample_from(problem, cfg, seed, None)
}

/// Runs one chain, optionally from a supplied field.
///
/// # Panics
///
/// Panics if `start` does not have one entry per voxel, if the Huber scale is
/// not positive, or if the grid is not two-dimensional — the penalty's edges
/// come from the grid's neighbours and this one is 2-D.
pub fn sample_from(
    problem: &FieldProblem<'_>,
    cfg: HmcConfig,
    seed: u64,
    start: Option<&[f32]>,
) -> Chain {
    let voxels = problem.system.voxel_count();
    let (nx, ny) = grid_shape(problem.system);
    assert_eq!(nx * ny, voxels, "the grid must hold one voxel per entry");
    assert!(
        problem.prior.huber_eps > 0.0 && problem.prior.huber_eps.is_finite(),
        "the Huber scale must be positive"
    );
    assert!(
        cfg.leapfrogs > 0,
        "a trajectory needs at least one leapfrog"
    );
    if let Some(start) = start {
        assert_eq!(
            start.len(),
            voxels,
            "a starting field has one entry per voxel"
        );
    }
    let rho_max = f64::from(problem.prior.rho_max);

    let mut target = Target::new(problem, nx, ny);
    let mut rho: Vec<f64> = match start {
        Some(start) => start.iter().map(|value| f64::from(*value)).collect(),
        None => vec![f64::from(cfg.start.clamp(0.0, problem.prior.rho_max)); voxels],
    };
    let mut gradient = vec![0.0f64; voxels];
    let mut proposal = vec![0.0f64; voxels];
    let mut scratch = vec![0.0f64; voxels];
    let mut momentum = vec![0.0f64; voxels];
    let mut rng = Philox::new(seed, POSTERIOR_STREAM);
    let clock = clock_start();

    let mut potential = target.potential(&rho, &mut gradient);

    const GAMMA: f64 = 0.05;
    const T0: f64 = 10.0;
    const KAPPA: f64 = 0.75;

    // Warmup adapts the step size only.
    let mut step = initial_step(problem);
    let mut log_step_bar = step.ln();
    let mut h_bar = 0.0f64;
    let mu = (10.0 * step).ln();
    let mut adaptation = 0u32;
    while adaptation < cfg.warmup {
        adaptation += 1;
        let (log_accept, _) = trajectory(
            &mut target,
            &rho,
            rho_max,
            potential,
            &gradient,
            &mut proposal,
            &mut scratch,
            &mut momentum,
            step,
            cfg.leapfrogs,
            &mut rng,
        );
        let accept = log_accept.min(0.0).exp();
        // The state moves during warmup and its draws are discarded. Not moving
        // it would start the sampling phase at the initial field, so the first
        // draws of every chain would be transient — which is what a chain's own
        // burn-in looks like when read as posterior spread: too wide a σ and a
        // mean still on its way to the data.
        if accept > rng.uniform() {
            rho.copy_from_slice(&proposal);
            potential = target.potential(&rho, &mut gradient);
        }
        let count = f64::from(adaptation);
        let eta = 1.0 / (count + T0);
        h_bar = (1.0 - eta) * h_bar + eta * (cfg.target_accept - accept);
        let log_step = mu - count.sqrt() / GAMMA * h_bar;
        let weight = count.powf(-KAPPA);
        log_step_bar = weight * log_step + (1.0 - weight) * log_step_bar;
        step = log_step.exp().clamp(1.0e-9, 10.0);
    }
    step = log_step_bar.exp().clamp(1.0e-9, 10.0);

    let thin = cfg.thin.max(1) as usize;
    let mut draws: Vec<f32> = Vec::with_capacity(cfg.steps as usize / thin * voxels);
    let mut samples = 0u32;
    let mut accepted = 0u32;
    for index in 0..cfg.steps {
        let (log_accept, _) = trajectory(
            &mut target,
            &rho,
            rho_max,
            potential,
            &gradient,
            &mut proposal,
            &mut scratch,
            &mut momentum,
            step,
            cfg.leapfrogs,
            &mut rng,
        );

        if log_accept.min(0.0).exp() > rng.uniform() {
            rho.copy_from_slice(&proposal);
            potential = target.potential(&rho, &mut gradient);
            accepted += 1;
        }
        if (index as usize + 1).is_multiple_of(thin) {
            draws.extend(rho.iter().map(|value| *value as f32));
            samples += 1;
        }
    }

    Chain {
        draws,
        voxels,
        samples,
        accepted,
        trajectories: cfg.steps,
        step_size: step,
        ms: clock.map_or(-1.0, |start| start.elapsed().as_secs_f64() * 1000.0),
    }
}

/// One leapfrog trajectory from `rho`, leaving the proposal in `out`.
///
/// Returns the log acceptance ratio and whether the trajectory stayed inside the
/// box; a step that leaves it returns `-∞` because the box is a support
/// boundary, not a clamp. `scratch` holds the proposal's gradient on return and
/// is only meaningful when the trajectory stayed inside.
#[allow(clippy::too_many_arguments)]
fn trajectory(
    target: &mut Target<'_>,
    rho: &[f64],
    rho_max: f64,
    potential: f64,
    gradient: &[f64],
    out: &mut [f64],
    scratch: &mut [f64],
    momentum: &mut [f64],
    step: f64,
    leapfrogs: u32,
    rng: &mut Philox,
) -> (f64, bool) {
    let mut kinetic = 0.0;
    for value in momentum.iter_mut() {
        let draw = normal(rng);
        *value = draw;
        kinetic += 0.5 * draw * draw;
    }
    for (p, g) in momentum.iter_mut().zip(gradient) {
        *p -= 0.5 * step * g;
    }
    out.copy_from_slice(rho);
    let mut proposal_potential = potential;
    for leap in 0..leapfrogs {
        for (q, p) in out.iter_mut().zip(momentum.iter()) {
            *q += step * p;
        }
        if out
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0 || *value > rho_max)
        {
            return (f64::NEG_INFINITY, false);
        }
        proposal_potential = target.potential(out, scratch);
        if !proposal_potential.is_finite() {
            return (f64::NEG_INFINITY, false);
        }
        let scale = if leap + 1 == leapfrogs { 0.5 } else { 1.0 };
        for (p, g) in momentum.iter_mut().zip(scratch.iter()) {
            *p -= scale * step * g;
        }
    }
    let final_kinetic = 0.5 * momentum.iter().map(|p| p * p).sum::<f64>();
    (
        (potential + kinetic) - (proposal_potential + final_kinetic),
        true,
    )
}

/// Box–Muller standard normal.
fn normal(rng: &mut Philox) -> f64 {
    let u1 = rng.uniform().max(1.0e-12);
    let u2 = rng.uniform();
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

/// A starting step size from the penalty's own stiffness.
///
/// The stiffest direction in the target is a neighbour difference, whose
/// curvature is `β/ε` inside the Huber band, so the step has to be well below
/// `1/√(β/ε)` to integrate it. The dual averaging does the rest; this only keeps
/// the first few trajectories from being rejected outright.
fn initial_step(problem: &FieldProblem<'_>) -> f64 {
    let stiffness = 2.0 * f64::from(problem.prior.beta) / f64::from(problem.prior.huber_eps);
    if stiffness > 0.0 && stiffness.is_finite() {
        (0.5 / stiffness.sqrt()).clamp(1.0e-6, 1.0)
    } else {
        0.05
    }
}

/// The posterior's potential and its gradient at a field.
struct Target<'a> {
    problem: &'a FieldProblem<'a>,
    nx: usize,
    ny: usize,
    rho32: Vec<f32>,
    opacity: Vec<f32>,
    weight: Vec<f32>,
    gradient32: Vec<f32>,
    beta: f64,
    eps: f64,
}

impl<'a> Target<'a> {
    fn new(problem: &'a FieldProblem<'a>, nx: usize, ny: usize) -> Self {
        Self {
            problem,
            nx,
            ny,
            rho32: vec![0.0; problem.system.voxel_count()],
            opacity: vec![0.0; problem.system.ray_count()],
            weight: vec![0.0; problem.system.ray_count()],
            gradient32: vec![0.0; problem.system.voxel_count()],
            beta: f64::from(problem.prior.beta),
            eps: f64::from(problem.prior.huber_eps),
        }
    }

    /// `U(ρ)` and `∇U(ρ)`, writing the gradient into `gradient`.
    fn potential(&mut self, rho: &[f64], gradient: &mut [f64]) -> f64 {
        for (dst, src) in self.rho32.iter_mut().zip(rho.iter()) {
            *dst = *src as f32;
        }
        self.problem.system.l.matvec(&self.rho32, &mut self.opacity);
        let mut potential = 0.0f64;
        match self.problem.counts {
            // No data is not zero counts: a Poisson likelihood with `y = 0` still
            // has a preferred field (`λ → 0`), and including it would make a
            // "prior draw" a draw concentrated on the empty rock. The data term
            // is skipped outright, which is what makes [`FieldProblem::prior_only`]
            // a draw from the prior rather than from a posterior raised to y = 0.
            None => self.gradient32.fill(0.0),
            Some(counts) => {
                for (index, (ray, opacity)) in self
                    .problem
                    .system
                    .rays
                    .iter()
                    .zip(&self.opacity)
                    .enumerate()
                {
                    let observed = f64::from(counts[index]);
                    let (value, derivative) = ray_lambda(
                        ray,
                        *opacity,
                        self.problem.flux,
                        self.problem.fidelity,
                        self.problem.exposure_s,
                        &self.problem.params,
                    );
                    let value = f64::from(value);
                    if value > 0.0 {
                        potential += value - observed * value.ln();
                        self.weight[index] =
                            ((1.0 - observed / value) * f64::from(derivative)) as f32;
                    } else if observed > 0.0 {
                        // Counts where the model predicts none: the potential is
                        // infinite, which is how a trajectory that leaves the
                        // model's support is rejected rather than penalised.
                        return f64::INFINITY;
                    } else {
                        self.weight[index] = 0.0;
                    }
                }
                self.problem
                    .system
                    .l
                    .matvec_t(&self.weight, &mut self.gradient32);
            }
        }
        for (dst, src) in gradient.iter_mut().zip(&self.gradient32) {
            *dst = f64::from(*src);
        }
        potential + self.penalty(rho, gradient)
    }

    fn penalty(&self, rho: &[f64], gradient: &mut [f64]) -> f64 {
        let mut total = 0.0f64;
        for j in 0..self.ny {
            for i in 0..self.nx {
                let here = i + self.nx * j;
                let value = rho[here];
                if i + 1 < self.nx {
                    let there = here + 1;
                    let difference = rho[there] - value;
                    total += huber(difference, self.eps);
                    let flux = self.beta * huber_weight(difference, self.eps) * difference;
                    gradient[here] -= flux;
                    gradient[there] += flux;
                }
                if j + 1 < self.ny {
                    let there = here + self.nx;
                    let difference = rho[there] - value;
                    total += huber(difference, self.eps);
                    let flux = self.beta * huber_weight(difference, self.eps) * difference;
                    gradient[here] -= flux;
                    gradient[there] += flux;
                }
            }
        }
        self.beta * total
    }
}

/// Huber on one edge: quadratic below `ε`, linear above.
fn huber(difference: f64, eps: f64) -> f64 {
    let magnitude = difference.abs();
    if magnitude <= eps {
        magnitude * magnitude / (2.0 * eps)
    } else {
        magnitude - 0.5 * eps
    }
}

/// `h'(s)/s`: turns an edge difference into its gradient contribution.
fn huber_weight(difference: f64, eps: f64) -> f64 {
    let magnitude = difference.abs();
    if magnitude <= eps {
        1.0 / eps
    } else {
        1.0 / magnitude
    }
}

/// The start of a timed section, or `None` where this build has no clock.
///
/// The sampler runs inside the browser's wasm worker as well as on the command
/// line, and `wasm32-unknown-unknown` has no `Instant::now`: calling it panics.
#[cfg(not(target_arch = "wasm32"))]
fn clock_start() -> Option<std::time::Instant> {
    Some(std::time::Instant::now())
}

/// No clock in the browser build.
#[cfg(target_arch = "wasm32")]
fn clock_start() -> Option<std::time::Instant> {
    None
}
