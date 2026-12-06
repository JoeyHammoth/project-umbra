//! A7's ensemble sampler: affine-invariant stretch moves over the void's
//! parameters.
//!
//! The forward model is the analytic chord of [`chords::chord_len`]: a ray that
//! crosses the void passes through `ℓ(θ)` metres less rock, so its expected
//! counts rise by `exp(κ ℓ)`, with `κ` the scene's contrast per metre. One
//! likelihood evaluation is therefore `O(rays)` chord intersections and no
//! voxelisation, which is what makes a sampler affordable here at all.
//!
//! # Why stretch moves, and why in a unit cube
//!
//! Affine invariance is the point: the nine parameters have different units and
//! spans (metres for the centre and the axes, radians for the orientation), and a
//! random-walk Metropolis would need a step size per parameter tuned by hand.
//! The stretch move of Goodman & Weare proposes along the line between two
//! walkers and accepts with `(d − 1) ln z`, which is invariant to any affine
//! rescaling of the target. Mapping the priors to the unit cube first makes the
//! initial ensemble span each prior rather than a guessed ball.
//!
//! # Diagnostics are the gate
//!
//! [`Ensemble::r_hat`] is the split-`R̂` of Gelman et al. (each walker split in
//! half, so a single drifting walker cannot hide inside the ensemble), and
//! [`Ensemble::tau`] is the integrated autocorrelation time by Sokal's window.
//! [`Ensemble::summary`] refuses to report a posterior whose `R̂` is above
//! [`R_HAT_GATE`]: a wide interval drawn from a chain that has not mixed is a
//! confident answer to the wrong question.

use crate::chords::chord_len;
use crate::{Bounds, PosteriorSummary, VoidParams, VoidPrior};
use umbra_core::{Primitive, Quat};

/// Number of sampled parameters: centre (3), semi-axes (3), Euler angles (3).
pub const DIMENSIONS: usize = 9;

/// The split-`R̂` above which [`Ensemble::summary`] refuses to report.
pub const R_HAT_GATE: f64 = 1.1;

/// One ray of the experiment, in world coordinates, metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: [f32; 3],
    /// Need not be normalised; [`chord_len`] normalises it.
    pub dir: [f32; 3],
}

/// The data and the forward model a sampler needs.
pub struct Problem<'a> {
    pub rays: &'a [Ray],
    /// Expected counts with no void, one per ray.
    pub lambda0: &'a [f32],
    /// Observed counts, one per ray.
    pub counts: &'a [f32],
    /// Log-rate gained per metre of rock the void removes, in m⁻¹.
    ///
    /// A scene property, not an inferred one: it is the same number for every
    /// ray, and inferring it jointly with the geometry would turn a nine-parameter
    /// problem into a ten-parameter one without a second observable to pin it.
    pub contrast_per_m: f32,
    /// Uniform prior on the centre and the semi-axes.
    pub prior: VoidPrior,
    /// Uniform prior on each Euler angle, in radians.
    pub angles: Bounds,
}

impl Problem<'_> {
    /// The parameters a point of the unit cube maps to.
    ///
    /// Centre and semi-axes are uniform between the prior's bounds; angles are
    /// uniform between [`Problem::angles`]. `u` outside `[0, 1]` is not clamped:
    /// the prior is a box, and a point outside it has zero density.
    pub fn params(&self, unit: &[f64; DIMENSIONS]) -> Option<VoidParams> {
        let map = |bounds: &[Bounds; 3], offset: usize| -> Option<[f32; 3]> {
            let mut out = [0.0f32; 3];
            for axis in 0..3 {
                let u = unit[offset + axis];
                if !(0.0..=1.0).contains(&u) {
                    return None;
                }
                let b = bounds[axis];
                out[axis] = (f64::from(b.min) + u * f64::from(b.span())) as f32;
            }
            Some(out)
        };
        let c = map(&self.prior.centre, 0)?;
        let semi = map(&self.prior.semi, 3)?;
        let mut angles = [0.0f32; 3];
        for axis in 0..3 {
            let u = unit[6 + axis];
            if !(0.0..=1.0).contains(&u) {
                return None;
            }
            angles[axis] = (f64::from(self.angles.min) + u * f64::from(self.angles.span())) as f32;
        }
        Some(VoidParams { c, semi, angles })
    }

    /// Nested-sampling evidence for the void model.
    ///
    /// `log_z` is `ln ∫ L π dθ` over the prior box, i.e. prior volume included.
    /// The likelihood's dropped constant cancels in [`Problem::log_bayes_factor`],
    /// so it is not restored here.
    pub fn log_evidence(
        &self,
        live: usize,
        seed: u64,
        max_iterations: usize,
    ) -> crate::nested::Evidence {
        crate::nested::nested(
            |unit| {
                let mut point = [0.0f64; DIMENSIONS];
                point.copy_from_slice(unit);
                self.log_posterior(&point)
            },
            DIMENSIONS,
            live,
            seed,
            max_iterations,
        )
    }

    /// `ln [Z_void / Z_null]`, the Bayes factor for a void against no void.
    ///
    /// Derived rather than re-integrated: the null model is a point (no
    /// parameters), so `Z_null = exp(Σ [n ln λ0 − λ0])`, and the constant
    /// `Σ n ln λ0` is exactly the one [`Problem::log_posterior`] drops. What is
    /// left is `ln ∫ exp(logp) dθ + Σ λ0`.
    ///
    /// This answers a different question from A6's frequentist `Z`: a Bayes
    /// factor compares the two models' predictive performance, and it can prefer
    /// a void that the scan calls insignificant, or the reverse, without either
    /// number being wrong.
    pub fn log_bayes_factor(&self, evidence: &crate::nested::Evidence) -> f64 {
        evidence.log_z
            + self
                .lambda0
                .iter()
                .map(|lambda| f64::from(*lambda))
                .sum::<f64>()
    }

    /// Log posterior at a point of the unit cube, up to a constant.
    ///
    /// Returns `NEG_INFINITY` outside the prior. The likelihood is Poisson on the
    /// counts with mean `λ_i = λ0_i exp(κ ℓ_i(θ))`; terms that do not depend on
    /// `θ` are dropped, and a mean that is not finite and positive is rejected
    /// rather than turned into a `NaN` that would poison the chain.
    pub fn log_posterior(&self, unit: &[f64; DIMENSIONS]) -> f64 {
        let Some(params) = self.params(unit) else {
            return f64::NEG_INFINITY;
        };
        let primitive = Primitive::Ellip {
            c: params.c,
            semi: params.semi,
            rot: euler_quat(params.angles),
        };
        let k = f64::from(self.contrast_per_m);
        let mut log_likelihood = 0.0f64;
        let mut sum_mean = 0.0f64;
        let mut sum_convolved = 0.0f64;
        for index in 0..self.rays.len() {
            let ray = self.rays[index];
            let length = f64::from(chord_len(&primitive, ray.origin, ray.dir));
            let exponent = k * length;
            let mean = f64::from(self.lambda0[index]) * exponent.exp();
            if !mean.is_finite() || mean <= 0.0 {
                return f64::NEG_INFINITY;
            }
            // `n ln μ = n ln λ0 + n κ ℓ`, and `Σ n ln λ0` does not depend on θ,
            // so it is dropped — the same convention as the other constants.
            // This is the difference between 1.07 ms and the spec's 1 ms for
            // 4k rays: one `ln` per ray disappears from every evaluation.
            sum_convolved += f64::from(self.counts[index]) * exponent;
            sum_mean += mean;
        }
        log_likelihood += sum_convolved - sum_mean;
        log_likelihood
    }
}

/// Z-Y-X Euler angles to a quaternion, the convention `VoidParams::angles`
/// documents.
fn euler_quat(angles: [f32; 3]) -> Quat {
    let [z, y, x] = angles.map(|a| a as f64);
    let (sz, cz) = (z / 2.0).sin_cos();
    let (sy, cy) = (y / 2.0).sin_cos();
    let (sx, cx) = (x / 2.0).sin_cos();
    Quat::new(
        (cz * cy * cx + sz * sy * sx) as f32,
        (cz * cy * sx - sz * sy * cx) as f32,
        (cz * sy * cx + sz * cy * sx) as f32,
        (sz * cy * cx - cz * sy * sx) as f32,
    )
}

/// How many walkers, how many steps, and the seed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// `2 × DIMENSIONS` is the floor for an affine-invariant ensemble; fewer
    /// walkers cannot span the space the stretch move needs.
    pub walkers: usize,
    /// Steps after burn-in, per walker.
    pub steps: usize,
    /// Steps discarded before sampling.
    pub burn_in: usize,
    /// Stretch scale `a`: proposals lie in `[1/a, a]` along the walker line.
    pub stretch: f64,
    pub seed: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            walkers: 2 * DIMENSIONS,
            steps: 2000,
            burn_in: 500,
            stretch: 2.0,
            seed: 0x00c0_ffee,
        }
    }
}

/// A finished ensemble: post-burn-in samples in unit-cube coordinates, plus the
/// diagnostics that say whether they may be summarised at all.
#[derive(Debug, Clone, PartialEq)]
pub struct Ensemble {
    /// Samples in unit-cube coordinates, walker-major: `walkers` blocks of
    /// `steps`.
    pub samples: Vec<[f64; DIMENSIONS]>,
    pub walkers: usize,
    pub steps: usize,
    pub accepted: u64,
    pub proposed: u64,
    /// Worst split-`R̂` over the nine parameters; `< 1.01` is well mixed.
    pub r_hat: f64,
    /// Worst integrated autocorrelation time over the nine parameters.
    pub tau: f64,
}

impl Ensemble {
    /// Fraction of stretch proposals accepted.
    pub fn acceptance(&self) -> f64 {
        if self.proposed == 0 {
            return 0.0;
        }
        self.accepted as f64 / self.proposed as f64
    }

    /// Whether the chain may be summarised: `R̂` inside the gate.
    pub fn is_converged(&self) -> bool {
        self.r_hat <= R_HAT_GATE
    }

    /// Median and 16th/84th percentiles of the centre and semi-axes.
    ///
    /// Returns `None` when [`Ensemble::is_converged`] is false. The caller gets
    /// no summary rather than a summary with a caveat it could forget to print.
    pub fn summary(&self, problem: &Problem<'_>) -> Option<PosteriorSummary> {
        self.summary_map(|unit| problem.params(unit))
    }

    /// [`Ensemble::summary`] with the caller's own parameter map.
    ///
    /// A pipeline whose likelihood is the scene's physics rather than
    /// `λ0 exp(κℓ)` still needs the same quantiles and the same gate; only the
    /// mapping from the unit cube differs.
    pub fn summary_map<F>(&self, params: F) -> Option<PosteriorSummary>
    where
        F: Fn(&[f64; DIMENSIONS]) -> Option<VoidParams>,
    {
        if !self.is_converged() || self.samples.is_empty() {
            return None;
        }
        let mut centre = [Bounds { min: 0.0, max: 0.0 }; 3];
        let mut semi = [Bounds { min: 0.0, max: 0.0 }; 3];
        for axis in 0..3 {
            let c_values: Vec<f64> = self
                .samples
                .iter()
                .filter_map(|unit| params(unit).map(|p| f64::from(p.c[axis])))
                .collect();
            let s_values: Vec<f64> = self
                .samples
                .iter()
                .filter_map(|unit| params(unit).map(|p| f64::from(p.semi[axis])))
                .collect();
            centre[axis] = interval(&c_values);
            semi[axis] = interval(&s_values);
        }
        Some(PosteriorSummary {
            centre,
            semi,
            log_evidence: None,
            log_bayes_factor: None,
        })
    }
}

/// 16th percentile, median and 84th percentile, as closed bounds.
fn interval(values: &[f64]) -> Bounds {
    if values.is_empty() {
        return Bounds { min: 0.0, max: 0.0 };
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let at = |fraction: f64| -> f64 {
        let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
        sorted[index.min(sorted.len() - 1)]
    };
    // The struct names the ends `min`/`max`; here they are the interval's ends.
    Bounds {
        min: at(0.16) as f32,
        max: at(0.84) as f32,
    }
}

/// Runs the ensemble sampler and returns the post-burn-in samples.
///
/// # Panics
///
/// If `config.walkers < 2 * DIMENSIONS` or `config.steps == 0`: both are caller
/// errors that would otherwise produce a chain that looks fine and is not.
pub fn sample(problem: &Problem<'_>, config: Config) -> Ensemble {
    sample_with(|unit| problem.log_posterior(unit), config)
}

/// [`sample`] with a caller-supplied log posterior on the unit cube.
///
/// The prior is still the cube, so a caller with a different forward model (the
/// scene's own physics, say) only has to provide the number; the seeding,
/// stretch move and diagnostics are shared.
pub fn sample_with<F>(log_posterior: F, config: Config) -> Ensemble
where
    F: Fn(&[f64; DIMENSIONS]) -> f64,
{
    assert!(
        config.walkers >= 2 * DIMENSIONS,
        "an affine-invariant ensemble needs at least {} walkers, got {}",
        2 * DIMENSIONS,
        config.walkers
    );
    assert!(
        config.steps > 0,
        "a chain with no steps has nothing to report"
    );
    assert!(config.stretch > 1.0, "the stretch scale must exceed 1");

    let walkers = config.walkers;
    let mut rng = Rng::new(config.seed);

    // A prior-wide initial ensemble is not a neutral choice: this posterior is
    // ~10³ nats above a random prior draw, and an affine-invariant ensemble
    // started across the whole box samples the prior instead of climbing — the
    // stretch move proposes along lines between walkers that are all far from
    // the mode, so almost every uphill jump is rejected. Seed it instead from a
    // cheap hill-climb: the prior's midpoint plus a few random starts, each
    // improved by coordinate steps that shrink by half.
    let mut start = [0.5f64; DIMENSIONS];
    let mut start_lp = log_posterior(&start);
    for _ in 0..8 {
        let mut candidate = [0.0f64; DIMENSIONS];
        for value in &mut candidate {
            *value = rng.unit();
        }
        let lp = log_posterior(&candidate);
        if lp > start_lp {
            start = candidate;
            start_lp = lp;
        }
    }
    let seed = hill_climb(&log_posterior, start, start_lp);

    let mut state: Vec<[f64; DIMENSIONS]> = (0..walkers)
        .map(|_| {
            let mut unit = seed;
            for value in &mut unit {
                *value = (*value + 0.01 * rng.normal()).clamp(0.0, 1.0);
            }
            unit
        })
        .collect();
    let mut logp: Vec<f64> = state.iter().map(&log_posterior).collect();

    let total = config.burn_in + config.steps;
    let mut samples: Vec<[f64; DIMENSIONS]> = Vec::with_capacity(walkers * config.steps);
    let mut accepted = 0u64;
    let mut proposed = 0u64;
    let complement = (0..walkers).collect::<Vec<usize>>();

    // Two interleaved halves is the usual ensemble update: walkers of one half
    // are updated against the other, which keeps the pair independent within a
    // step. With an even walker count the halves have equal size.
    for step in 0..total {
        for half in 0..2 {
            for index in (half..walkers).step_by(2) {
                // A partner from the other half, chosen uniformly.
                let partner = {
                    let offset = rng.below(complement.len());
                    let candidate = complement[offset];
                    if candidate % 2 == half {
                        (candidate + 1) % walkers
                    } else {
                        candidate
                    }
                };
                if partner == index {
                    continue;
                }
                let z = stretch(&mut rng, config.stretch);
                let mut proposal = [0.0f64; DIMENSIONS];
                for dim in 0..DIMENSIONS {
                    proposal[dim] =
                        state[partner][dim] + z * (state[index][dim] - state[partner][dim]);
                }
                proposed += 1;
                let candidate = log_posterior(&proposal);
                let log_ratio = (DIMENSIONS as f64 - 1.0) * z.ln() + candidate - logp[index];
                if log_ratio >= 0.0 || rng.unit().ln() < log_ratio {
                    state[index] = proposal;
                    logp[index] = candidate;
                    accepted += 1;
                }
            }
        }
        if step >= config.burn_in {
            samples.extend_from_slice(&state);
        }
    }

    let (r_hat, tau) = diagnostics(&samples, walkers, config.steps);
    Ensemble {
        samples,
        walkers,
        steps: config.steps,
        accepted,
        proposed,
        r_hat,
        tau,
    }
}

/// Coordinate hill-climb: for each dimension, try a step each way, keep it if
/// the posterior improves, and halve every step. It is not an optimiser so much
/// as a way to get the ensemble's starting ball into the typical set; the sample
/// is what carries the statistics.
fn hill_climb<F>(
    log_posterior: &F,
    mut best: [f64; DIMENSIONS],
    mut best_lp: f64,
) -> [f64; DIMENSIONS]
where
    F: Fn(&[f64; DIMENSIONS]) -> f64,
{
    let mut step = 0.2f64;
    while step > 1e-3 {
        let mut improved = true;
        while improved {
            improved = false;
            for dim in 0..DIMENSIONS {
                for sign in [-1.0, 1.0] {
                    let mut candidate = best;
                    let value = candidate[dim] + sign * step;
                    if !(0.0..=1.0).contains(&value) {
                        continue;
                    }
                    candidate[dim] = value;
                    let lp = log_posterior(&candidate);
                    if lp > best_lp {
                        best = candidate;
                        best_lp = lp;
                        improved = true;
                    }
                }
            }
        }
        step *= 0.5;
    }
    best
}

/// `g(z) ∝ 1/√z` on `[1/a, a]`, the stretch move's proposal.
fn stretch(rng: &mut Rng, a: f64) -> f64 {
    let u = rng.unit();
    ((a - 1.0) * u + 1.0).powi(2) / a
}

/// Split-`R̂` and integrated autocorrelation time, both worst-case over the
/// parameters.
fn diagnostics(samples: &[[f64; DIMENSIONS]], walkers: usize, steps: usize) -> (f64, f64) {
    if samples.len() < walkers * steps || steps < 4 || walkers < 2 {
        return (f64::INFINITY, f64::INFINITY);
    }
    let half = steps / 2;
    let mut worst_r = 1.0f64;
    let mut worst_tau = 0.0f64;
    let mut chain = vec![0.0f64; half];

    for dim in 0..DIMENSIONS {
        // 2 × walkers chains, each of `half` steps.
        let chains = 2 * walkers;
        let mut means = vec![0.0f64; chains];
        let mut variances = vec![0.0f64; chains];
        for walker in 0..walkers {
            for (part, offset) in [(0usize, 0usize), (1, half)] {
                chain.fill(0.0);
                for (step, value) in chain.iter_mut().enumerate() {
                    *value = samples[walker * steps + offset + step][dim];
                }
                let mean = chain.iter().sum::<f64>() / half as f64;
                let variance = chain
                    .iter()
                    .map(|value| (value - mean).powi(2))
                    .sum::<f64>()
                    / (half - 1) as f64;
                means[part * walkers + walker] = mean;
                variances[part * walkers + walker] = variance;
            }
        }
        let within = variances.iter().sum::<f64>() / chains as f64;
        if within <= 0.0 {
            continue;
        }
        let grand = means.iter().sum::<f64>() / chains as f64;
        let between =
            means.iter().map(|mean| (mean - grand).powi(2)).sum::<f64>() / (chains - 1) as f64;
        let variance = (half - 1) as f64 / half as f64 * within + between / half as f64;
        let r_hat = (variance / within).sqrt();
        if r_hat.is_finite() {
            worst_r = worst_r.max(r_hat);
        }

        // Autocorrelation of the walker-averaged chain: sum the positive
        // autocovariances until the first non-positive lag, which is Sokal's
        // simplest window and avoids a truncation constant chosen by eye.
        let mut tau = 1.0f64;
        for lag in 1..half {
            let mut numerator = 0.0;
            let mut denominator = 0.0;
            for walker in 0..walkers {
                let series = &samples[walker * steps..(walker + 1) * steps];
                let mean = series.iter().map(|unit| unit[dim]).sum::<f64>() / steps as f64;
                for (earlier, later) in series.iter().zip(series[lag..].iter()) {
                    numerator += (earlier[dim] - mean) * (later[dim] - mean);
                }
                for unit in series {
                    denominator += (unit[dim] - mean).powi(2);
                }
            }
            if denominator <= 0.0 {
                break;
            }
            let rho = numerator / denominator;
            if rho <= 0.0 {
                break;
            }
            tau += 2.0 * rho;
        }
        if tau.is_finite() {
            worst_tau = worst_tau.max(tau);
        }
    }
    (worst_r, worst_tau)
}

/// xorshift64*: deterministic, dependency-free, and good enough for proposals
/// whose correctness the acceptance ratio, not the stream, has to guarantee.
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self { state: seed.max(1) }
    }

    fn next(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Uniform on `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform integer on `[0, bound)`.
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    /// Standard normal by Box–Muller, for the initial jitter only.
    fn normal(&mut self) -> f64 {
        let u1 = self.unit().max(1e-12);
        let u2 = self.unit();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two orthogonal parallel beams through a box, `rays` total, each starting
    /// outside the void and travelling along an axis.
    ///
    /// One beam alone cannot separate an off-axis centre from a larger radius:
    /// sliding the sphere and growing it keeps every chord on that side nearly
    /// unchanged, which is a genuine degeneracy and not a sampler defect. The
    /// second axis gives the centre a lever the rays along the first do not.
    fn beam(
        rays: usize,
        lambda0: f32,
        contrast: f32,
        truth: VoidParams,
    ) -> (Vec<Ray>, Vec<f32>, Vec<f32>) {
        let side = ((rays / 2) as f64).sqrt().ceil() as usize;
        let mut origins = Vec::with_capacity(2 * side * side);
        for y in 0..side {
            for x in 0..side {
                let px = (x as f32 / (side - 1).max(1) as f32 - 0.5) * 3.0;
                let py = (y as f32 / (side - 1).max(1) as f32 - 0.5) * 3.0;
                origins.push(Ray {
                    origin: [px, py, -2.0],
                    dir: [0.0, 0.0, 1.0],
                });
                origins.push(Ray {
                    origin: [-2.0, px, py],
                    dir: [1.0, 0.0, 0.0],
                });
            }
        }
        let primitive = Primitive::Ellip {
            c: truth.c,
            semi: truth.semi,
            rot: euler_quat(truth.angles),
        };
        // The model is `λ = λ0 exp(κ ℓ)`, so λ0 is the **no-void** expectation.
        // Feeding it the with-void expectation double-counts the void: the fit
        // then prefers zero chord length and walks the sphere out of the beam.
        let no_void = vec![lambda0; origins.len()];
        let counts: Vec<f32> = origins
            .iter()
            .map(|ray| {
                let length = chord_len(&primitive, ray.origin, ray.dir);
                lambda0 * (contrast * length).exp()
            })
            .collect();
        // `(rays, λ0, counts)`, the order `Problem` takes.
        (origins, no_void, counts)
    }

    fn prior() -> VoidPrior {
        VoidPrior {
            centre: [Bounds {
                min: -1.0,
                max: 1.0,
            }; 3],
            semi: [Bounds { min: 0.1, max: 0.8 }; 3],
            with_null_model: false,
        }
    }

    fn problem<'a>(rays: &'a [Ray], lambda0: &'a [f32], counts: &'a [f32]) -> Problem<'a> {
        Problem {
            rays,
            lambda0,
            counts,
            contrast_per_m: 0.4,
            prior: prior(),
            angles: Bounds {
                min: -0.2,
                max: 0.2,
            },
        }
    }

    #[test]
    fn euler_identity_is_the_identity_quaternion() {
        let q = euler_quat([0.0, 0.0, 0.0]);
        assert!((q.w - 1.0).abs() < 1e-6);
        assert!(q.x.abs() < 1e-6 && q.y.abs() < 1e-6 && q.z.abs() < 1e-6);
    }

    #[test]
    fn a_point_outside_the_prior_has_no_density() {
        let (rays, lambda0, counts) = beam(
            100,
            1000.0,
            0.4,
            VoidParams {
                c: [0.0; 3],
                semi: [0.5; 3],
                angles: [0.0; 3],
            },
        );
        let problem = problem(&rays, &lambda0, &counts);
        let mut unit = [0.5f64; DIMENSIONS];
        assert!(problem.log_posterior(&unit).is_finite());
        unit[0] = -0.01;
        assert_eq!(problem.log_posterior(&unit), f64::NEG_INFINITY);
    }

    #[test]
    fn the_sampler_recovers_an_injected_void() {
        let truth = VoidParams {
            c: [0.1, -0.1, 0.0],
            semi: [0.45, 0.45, 0.45],
            angles: [0.0; 3],
        };
        let (rays, lambda0, counts) = beam(400, 1000.0, 0.4, truth);
        let problem = problem(&rays, &lambda0, &counts);
        let ensemble = sample(
            &problem,
            Config {
                walkers: 2 * DIMENSIONS,
                steps: 1500,
                burn_in: 500,
                stretch: 2.0,
                seed: 7,
            },
        );
        assert!(
            ensemble.is_converged(),
            "split R̂ = {} over {} walkers",
            ensemble.r_hat,
            ensemble.walkers
        );
        assert!(ensemble.tau.is_finite() && ensemble.tau > 0.0);
        let summary = ensemble.summary(&problem).expect("converged summary");
        for axis in 0..3 {
            let median =
                0.5 * (f64::from(summary.centre[axis].min) + f64::from(summary.centre[axis].max));
            assert!(
                (median - f64::from(truth.c[axis])).abs() < 0.08,
                "centre axis {axis}: median {median} vs truth {}",
                truth.c[axis]
            );
            let semi =
                0.5 * (f64::from(summary.semi[axis].min) + f64::from(summary.semi[axis].max));
            assert!(
                (semi - f64::from(truth.semi[axis])).abs() < 0.1,
                "semi axis {axis}: median {semi} vs truth {}",
                truth.semi[axis]
            );
        }
    }

    /// The truth as a point of the unit cube, for probes that hold the other
    /// parameters fixed.
    fn unit_of(problem: &Problem<'_>, params: VoidParams) -> [f64; DIMENSIONS] {
        let mut unit = [0.0f64; DIMENSIONS];
        for axis in 0..3 {
            let c = problem.prior.centre[axis];
            unit[axis] = (f64::from(params.c[axis]) - f64::from(c.min)) / f64::from(c.span());
            let s = problem.prior.semi[axis];
            unit[3 + axis] =
                (f64::from(params.semi[axis]) - f64::from(s.min)) / f64::from(s.span());
            unit[6 + axis] = (f64::from(params.angles[axis]) - f64::from(problem.angles.min))
                / f64::from(problem.angles.span());
        }
        unit
    }

    #[test]
    fn the_likelihood_peaks_at_the_injected_parameters() {
        let truth = VoidParams {
            c: [0.1, -0.1, 0.0],
            semi: [0.45; 3],
            angles: [0.0; 3],
        };
        let (rays, lambda0, counts) = beam(400, 1000.0, 0.4, truth);
        let problem = problem(&rays, &lambda0, &counts);
        let base = unit_of(&problem, truth);
        let at_truth = problem.log_posterior(&base);
        assert!(at_truth.is_finite());
        for axis in 0..3 {
            // Start from the truth's own fraction: the sweep compares against
            // the truth's value, so defaulting the argmax to the box's edge
            // would report the edge whenever nothing beats the truth.
            let mut best = (base[axis], at_truth);
            for step in 0..41 {
                let mut unit = base;
                let fraction = step as f64 / 40.0;
                unit[axis] = fraction;
                let value = problem.log_posterior(&unit);
                if value > best.1 {
                    best = (fraction, value);
                }
            }
            let best_x = f64::from(problem.prior.centre[axis].min)
                + best.0 * f64::from(problem.prior.centre[axis].span());
            assert!(
                (best_x - f64::from(truth.c[axis])).abs() < 0.15,
                "axis {axis}: likelihood peaks at {best_x}, truth {}",
                truth.c[axis]
            );
        }
    }

    #[test]
    fn too_small_an_ensemble_is_a_caller_error() {
        let (rays, lambda0, counts) = beam(
            100,
            100.0,
            0.4,
            VoidParams {
                c: [0.0; 3],
                semi: [0.4; 3],
                angles: [0.0; 3],
            },
        );
        let problem = problem(&rays, &lambda0, &counts);
        let small = std::panic::catch_unwind(|| {
            sample(
                &problem,
                Config {
                    walkers: DIMENSIONS,
                    steps: 10,
                    burn_in: 5,
                    stretch: 2.0,
                    seed: 1,
                },
            )
        });
        assert!(small.is_err(), "an under-filled ensemble must not run");
    }

    #[test]
    fn a_chain_that_never_mixes_is_not_summarised() {
        let ensemble = Ensemble {
            samples: vec![[0.0; DIMENSIONS]; 4],
            walkers: 2,
            steps: 2,
            accepted: 0,
            proposed: 1,
            r_hat: 3.0,
            tau: 1.0,
        };
        let (rays, lambda0, counts) = beam(
            50,
            100.0,
            0.4,
            VoidParams {
                c: [0.0; 3],
                semi: [0.4; 3],
                angles: [0.0; 3],
            },
        );
        let problem = problem(&rays, &lambda0, &counts);
        assert!(ensemble.summary(&problem).is_none());
        assert!(!ensemble.is_converged());
    }
}
