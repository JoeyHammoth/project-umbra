//! A7's nested-sampling evidence.
//!
//! The ensemble sampler answers "where is the void?"; this answers "is a void
//! there at all?". Nested sampling integrates the likelihood over the prior by
//! compressing the prior volume: with `N` live points the volume shrinks by
//! `exp(-1/N)` per iteration, so the evidence is a weighted sum over likelihood
//! levels rather than a multidimensional quadrature.
//!
//! # Slice moves, and why not reuse the stretch move
//!
//! Each dead point must be replaced by a draw from the prior **restricted to
//! `L > L_i`**. The stretch move samples the posterior, not a truncated prior, so
//! it cannot be used here; a slice sampler can, because its only requirement is
//! a likelihood threshold. The slice is stepped out along a random direction,
//! clipped to the unit cube, and shrunk when a candidate falls below the
//! threshold — the standard construction, and correct for any connected slice.
//!
//! # What the number means
//!
//! [`Evidence::log_z`] is `ln ∫ L(θ) π(θ) dθ` over the unit cube, i.e. the prior
//! volume is included. For the void model the Bayes factor against "no void" is
//! `ln Z_void − ln Z_null`, and [`crate::sampler::Problem::log_bayes_factor`]
//! computes it with the constant terms that cancel already cancelled. It is a
//! different question from the frequentist `Z` of A6: a Bayes factor compares two
//! models' predictive performance, not the probability of the data under one of
//! them, and the two can disagree without either being wrong.

/// Result of one nested-sampling run.
#[derive(Debug, Clone, PartialEq)]
pub struct Evidence {
    /// `ln ∫ L π dθ`, prior volume included.
    pub log_z: f64,
    /// Standard error on `log_z`, from the compressed-volume weights.
    pub log_z_err: f64,
    /// Dead points in the order they were removed, in unit-cube coordinates.
    pub samples: Vec<Vec<f64>>,
    /// Replacements attempted (one dead point each).
    pub iterations: usize,
}

/// Runs nested sampling on the unit cube with `live` points.
///
/// `log_like` is the **log likelihood only** — the prior is the uniform cube, so
/// the caller maps its parameters into `[0, 1]^d` first. Stops when the live
/// points' remaining evidence is below `1e-3` of the accumulated total, or after
/// `max_iterations`, whichever comes first; the second bound is a safety net for
/// a likelihood that never concentrates.
pub fn nested<F>(log_like: F, dim: usize, live: usize, seed: u64, max_iterations: usize) -> Evidence
where
    F: Fn(&[f64]) -> f64,
{
    assert!(dim > 0, "a nested run needs at least one parameter");
    assert!(
        live >= 2,
        "two live points is the minimum for a volume estimate"
    );
    let mut rng = Rng::new(seed);

    let mut points: Vec<(f64, Vec<f64>)> = (0..live)
        .map(|_| {
            let point: Vec<f64> = (0..dim).map(|_| rng.unit()).collect();
            (log_like(&point), point)
        })
        .collect();
    points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut log_z = f64::NEG_INFINITY;
    let mut log_weights: Vec<f64> = Vec::with_capacity(max_iterations);
    let mut log_likelihoods: Vec<f64> = Vec::with_capacity(max_iterations);
    let mut samples: Vec<Vec<f64>> = Vec::with_capacity(max_iterations);
    let shrink = (live as f64).recip();

    let mut iterations = 0usize;
    while iterations < max_iterations {
        let log_lowest = points[0].0;
        // The volume removed at this iteration: e^{-i/N} - e^{-(i+1)/N}.
        let log_w = log_minus_exp(
            -(iterations as f64) * shrink,
            -((iterations + 1) as f64) * shrink,
        );
        let term = log_lowest + log_w;
        log_z = log_add(log_z, term);
        log_weights.push(term);
        log_likelihoods.push(log_lowest);
        samples.push(points[0].1.clone());

        iterations += 1;

        // Remaining live evidence: a crude bound is the best live likelihood
        // times the volume left. When it is negligible the integral is done.
        let log_remaining = points.last().map_or(f64::NEG_INFINITY, |p| p.0)
            + log_minus_exp(-((iterations + 1) as f64) * shrink, f64::NEG_INFINITY);
        if log_remaining < log_z - 10.0 {
            break;
        }

        // Replace the lowest point with a draw from the prior truncated at its
        // likelihood. Start from a random live point, which is inside the slice.
        let start = points[1 + rng.below(live - 1)].1.clone();
        let replacement = slice_point(&log_like, &start, log_lowest, &mut rng, dim);
        points[0] = (log_like(&replacement), replacement);
        points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    }

    // The live points that never died share the remaining volume equally: each
    // carries one live point's worth of prior mass, not the whole remainder.
    let remaining_log_volume =
        log_minus_exp(-(iterations as f64) * shrink, f64::NEG_INFINITY) - (live as f64).ln();
    for (log_like, point) in &points {
        let term = log_like + remaining_log_volume;
        log_z = log_add(log_z, term);
        log_weights.push(term);
        log_likelihoods.push(*log_like);
        samples.push(point.clone());
    }

    // Skilling's information: H = Σ p_i ln L_i − ln Z, with p_i = L_i w_i / Z.
    // Var(lnZ) ≈ H / N.
    let mut information = -log_z;
    for (term, log_like) in log_weights.iter().zip(&log_likelihoods) {
        let weight = (term - log_z).exp();
        information += weight * log_like;
    }
    Evidence {
        log_z,
        log_z_err: (information.max(0.0) / live as f64).sqrt(),
        samples,
        iterations,
    }
}

/// One slice-sampling draw from `{x : log_like(x) > threshold}` inside the cube.
fn slice_point<F>(
    log_like: &F,
    start: &[f64],
    threshold: f64,
    rng: &mut Rng,
    dim: usize,
) -> Vec<f64>
where
    F: Fn(&[f64]) -> f64,
{
    // Draw on the surface of the unit sphere; axis-aligned moves would explore a
    // sharp ridge far too slowly.
    let mut dir: Vec<f64> = (0..dim).map(|_| rng.normal()).collect();
    let norm = dir.iter().map(|value| value * value).sum::<f64>().sqrt();
    if norm > 0.0 {
        for value in &mut dir {
            *value /= norm;
        }
    }

    let width = 0.1f64;
    let mut left = -rng.unit() * width;
    let mut right = left + width;
    let at = |t: f64| -> Option<Vec<f64>> {
        let mut point = Vec::with_capacity(dim);
        for axis in 0..dim {
            let value = start[axis] + t * dir[axis];
            if !(0.0..=1.0).contains(&value) {
                return None;
            }
            point.push(value);
        }
        Some(point)
    };
    let inside = |t: f64| at(t).is_some_and(|point| log_like(&point) > threshold);

    // Step out, at most 32 widths each way: a slice wider than 3.2 cube units is
    // already most of the prior, and unbounded expansion on a flat likelihood
    // would never stop.
    let mut steps = 0;
    while steps < 32 && inside(left) {
        left -= width;
        steps += 1;
    }
    steps = 0;
    while steps < 32 && inside(right) {
        right += width;
        steps += 1;
    }

    // Shrink from a uniform draw on the slice.
    for _ in 0..200 {
        let t = left + (right - left) * rng.unit();
        if let Some(point) = at(t) {
            if log_like(&point) > threshold {
                return point;
            }
        }
        // Shrink toward the current draw, keeping the slice interval valid.
        if t > 0.0 {
            right = t;
        } else {
            left = t;
        }
    }
    // A slice narrower than the numeric noise: take the starting point, which is
    // inside it by construction.
    start.to_vec()
}

/// ln(e^a − e^b) for a > b, stable for the sizes nested sampling produces.
fn log_minus_exp(a: f64, b: f64) -> f64 {
    if b == f64::NEG_INFINITY {
        return a;
    }
    a + (-(b - a).exp()).ln_1p()
}

/// ln(e^a + e^b).
fn log_add(a: f64, b: f64) -> f64 {
    if a == f64::NEG_INFINITY {
        return b;
    }
    if b == f64::NEG_INFINITY {
        return a;
    }
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    hi + (lo - hi).exp().ln_1p()
}

/// xorshift64*, deterministic toys.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let u1 = self.unit().max(1e-12);
        let u2 = self.unit();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three independent Gaussian parameters, mapped from the unit cube.
    /// Each has mean 0.5 and sd 0.1, so the analytic evidence is
    /// `(0.1 √(2π))³`.
    fn gaussian(point: &[f64]) -> f64 {
        point
            .iter()
            .map(|value| -0.5 * ((value - 0.5) / 0.1).powi(2))
            .sum()
    }

    #[test]
    fn evidence_matches_a_brute_force_grid_on_three_parameters() {
        let (low, high, cells) = (0.15f64, 0.85f64, 140usize);
        let step = (high - low) / cells as f64;
        let mut grid = 0.0f64;
        for i in 0..cells {
            for j in 0..cells {
                for k in 0..cells {
                    let point = [
                        low + (i as f64 + 0.5) * step,
                        low + (j as f64 + 0.5) * step,
                        low + (k as f64 + 0.5) * step,
                    ];
                    grid += gaussian(&point).exp() * step.powi(3);
                }
            }
        }
        let grid_logz = grid.ln();

        let evidence = nested(gaussian, 3, 400, 7, 20_000);
        assert!(
            (evidence.log_z - grid_logz).abs() < 0.2,
            "nested {} vs grid {}",
            evidence.log_z,
            grid_logz
        );
        assert!(
            evidence.log_z_err > 0.0 && evidence.log_z_err < 0.15,
            "the error estimate should be small and positive, got {}",
            evidence.log_z_err
        );
        let analytic = 3.0 * (0.1 * (2.0 * std::f64::consts::PI).sqrt()).ln();
        assert!(
            (evidence.log_z - analytic).abs() < 0.2,
            "nested {} vs analytic {}",
            evidence.log_z,
            analytic
        );
    }

    #[test]
    fn a_flat_likelihood_returns_the_prior_volume() {
        // ln Z = ln(1) = 0: the cube is the prior.
        let evidence = nested(|_| 0.0, 3, 50, 1, 5000);
        assert!(
            evidence.log_z.abs() < 1e-3,
            "flat evidence {}",
            evidence.log_z
        );
    }
}
