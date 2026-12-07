//! A11's field sampler, checked against targets whose answers are known.
//!
//! A sampler is only worth what its validation is worth. Three things are
//! measured here, and each of them fails for a different mistake:
//!
//! | Test | What a failure means |
//! |---|---|
//! | the gradient against a difference quotient | the potential and its derivative disagree, so the integrator follows a different target |
//! | one voxel and two voxels against brute-force integration | the chain is not sampling the posterior — wrong measure, wrong box, or a missing penalty term |
//! | no data at all against the uniform prior | the target is right but the chain has not mixed, since the answer is a flat box |
//!
//! None of them is the calibration campaign: that asks whether the intervals
//! cover, over hundreds of voxels of a real geometry, and lives in
//! `umbra posterior`.

use umbra_core::{Csr, Grid2, GridAny};
use umbra_forward::expected::{ray_lambda, ForwardParams};
use umbra_forward::{RayCell, System};
use umbra_physics::{generate_default, Fidelity, FluxTable};
use umbra_stats::posterior::{sample, Chain, FieldPrior, FieldProblem, HmcConfig, SampledSigma};

/// A grid whose rows are rays, each listing `(voxel, path_cm)`.
fn system(nx: usize, ny: usize, rows: &[&[(u32, f32)]]) -> System {
    let mut indptr = vec![0u32];
    let mut indices = Vec::new();
    let mut data = Vec::new();
    for row in rows {
        for (voxel, path) in row.iter() {
            indices.push(*voxel);
            data.push(*path);
        }
        indptr.push(indices.len() as u32);
    }
    let rays = rows
        .iter()
        .map(|_| RayCell {
            det: 0,
            zen: 0.0,
            az: 0.0,
            k_scale: 1.0e4,
        })
        .collect();
    System {
        l: Csr::new(indptr, indices, data),
        rays,
        grid: GridAny::Two(Grid2::new([nx as u32, ny as u32], [0.0, 0.0], 0.5)),
        poses: Vec::new(),
    }
}

/// `λ` at a field, at L0, one entry per ray.
fn lambda_at(system: &System, rho: &[f32], flux: &FluxTable, exposure_s: f32) -> Vec<f32> {
    (0..system.ray_count())
        .map(|index| {
            let x: f32 = system
                .l
                .row(index)
                .map(|(voxel, path)| path * rho[voxel])
                .sum();
            ray_lambda(
                &system.rays[index],
                x,
                flux,
                Fidelity::L0,
                exposure_s,
                &ForwardParams::default(),
            )
            .0
        })
        .collect()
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

/// The log posterior at a field, computed independently of the sampler.
fn log_density(
    system: &System,
    counts: &[f32],
    prior: FieldPrior,
    rho: &[f32],
    flux: &FluxTable,
    exposure_s: f32,
) -> f64 {
    let mut total = 0.0f64;
    for index in 0..system.ray_count() {
        let x: f32 = system
            .l
            .row(index)
            .map(|(voxel, path)| path * rho[voxel])
            .sum();
        let (value, _) = ray_lambda(
            &system.rays[index],
            x,
            flux,
            Fidelity::L0,
            exposure_s,
            &ForwardParams::default(),
        );
        let value = f64::from(value);
        if value <= 0.0 {
            return f64::NEG_INFINITY;
        }
        // The log *posterior*, not the potential: `U = Σ(λ − y ln λ)` and the
        // density is `exp(−U)`, so the sign here is what makes the mass sit on
        // the true field rather than on the end of the box.
        total -= value - f64::from(counts[index]) * value.ln();
    }
    let GridAny::Two(grid) = &system.grid else {
        return total;
    };
    let (nx, ny) = (grid.n[0] as usize, grid.n[1] as usize);
    let eps = f64::from(prior.huber_eps);
    let mut penalty = 0.0;
    for j in 0..ny {
        for i in 0..nx {
            let here = i + nx * j;
            if i + 1 < nx {
                penalty += huber(f64::from(rho[here + 1]) - f64::from(rho[here]), eps);
            }
            if j + 1 < ny {
                penalty += huber(f64::from(rho[here + nx]) - f64::from(rho[here]), eps);
            }
        }
    }
    total - f64::from(prior.beta) * penalty
}

#[test]
fn the_potential_gradient_matches_a_difference_quotient() {
    // Four voxels, two rays crossing them differently, and a penalty with live
    // edges: the gradient has a data part and a prior part, and a sign error in
    // either would still integrate to a plausible chain.
    let flux = generate_default();
    let system = system(2, 2, &[&[(0, 120.0), (1, 80.0)], &[(1, 40.0), (3, 160.0)]]);
    let counts = [410.0f32, 980.0];
    let prior = FieldPrior {
        beta: 20.0,
        huber_eps: 0.05,
        rho_max: 4.0,
    };
    let problem = FieldProblem {
        system: &system,
        counts: Some(&counts),
        flux: &flux,
        fidelity: Fidelity::L0,
        exposure_s: 1000.0,
        params: ForwardParams::default(),
        prior,
    };
    let rho = [2.61f32, 2.44, 2.70, 2.55];
    let (_, gradient) = problem.potential(&rho);
    // The target converts the field to f32 before the forward pass, so a step
    // much below a part in 10⁴ of the density would be rounded away and the
    // *test* would be measuring f32 rather than the gradient. 1e-3 is small
    // enough that the difference quotient has not curved and large enough that
    // every bit of it survives.
    let step = 1.0e-3f32;
    for voxel in 0..4 {
        let mut plus = rho;
        let mut minus = rho;
        plus[voxel] += step;
        minus[voxel] -= step;
        let (up, _) = problem.potential(&plus);
        let (down, _) = problem.potential(&minus);
        let numeric = (up - down) / (2.0 * f64::from(step));
        let analytic = f64::from(gradient[voxel]);
        let relative = (numeric - analytic).abs() / analytic.abs().max(1.0);
        assert!(
            relative < 1e-3,
            "voxel {voxel}: numeric {numeric} analytic {analytic} (relative {relative})"
        );
    }
}

#[test]
fn the_penalty_is_in_the_gradient_and_not_only_in_the_potential() {
    // Two voxels inside the Huber band, no data: the gradient must pull them
    // together with `β (ρ_j − ρ_k)/ε`. A sampler missing this term has the prior
    // in its potential and not in its dynamics, which is a subtle way to sample
    // the wrong measure while looking well behaved.
    let flux = generate_default();
    let system = system(2, 1, &[&[(0, 100.0)]]);
    let prior = FieldPrior {
        beta: 20.0,
        huber_eps: 0.05,
        rho_max: 4.0,
    };
    let problem = FieldProblem {
        system: &system,
        counts: None,
        flux: &flux,
        fidelity: Fidelity::L0,
        exposure_s: 1000.0,
        params: ForwardParams::default(),
        prior,
    };
    let rho = [2.0f32, 2.02];
    let (_, gradient) = problem.potential(&rho);
    let scale = f64::from(prior.beta) * 0.02 / f64::from(prior.huber_eps);
    // `U` grows as the pair separates, so the lower voxel is pushed up and the
    // higher one down: the two gradients are equal and opposite, and the signs
    // are the assertion.
    assert!(
        (f64::from(gradient[0]) + scale).abs() < 1e-3,
        "voxel 0: {} vs {}",
        gradient[0],
        -scale
    );
    assert!(
        (f64::from(gradient[1]) - scale).abs() < 1e-3,
        "voxel 1: {} vs {scale}",
        gradient[1]
    );
}

#[test]
fn one_voxel_matches_its_brute_force_posterior() {
    // One ray, one voxel, a flat prior: the posterior is a 1-D function whose
    // quantiles can be computed by integration, so "the sampler is right" is a
    // comparison rather than a claim.
    let flux = generate_default();
    let system = system(1, 1, &[&[(0, 200.0)]]);
    let counts = lambda_at(&system, &[2.0], &flux, 1000.0);
    assert!(counts[0] > 1000.0, "the cell needs to be counted well");
    let prior = FieldPrior::flat(4.0);
    let problem = FieldProblem {
        system: &system,
        counts: Some(&counts),
        flux: &flux,
        fidelity: Fidelity::L0,
        exposure_s: 1000.0,
        params: ForwardParams::default(),
        prior,
    };
    let chain = sample(
        &problem,
        HmcConfig {
            steps: 2000,
            thin: 1,
            warmup: 500,
            ..HmcConfig::default()
        },
        0x51DE_0001,
    );
    assert_eq!(chain.samples, 2000);
    assert!(
        chain.acceptance() > 0.3,
        "acceptance {}",
        chain.acceptance()
    );

    // Brute force: 200 000 cells over the box, and the CDF read at the three
    // percentiles the interval is made of.
    let steps = 200_000usize;
    let spacing = 4.0 / (steps - 1) as f64;
    // The log posterior's value at its mode is of order `y ln y − y` — 10⁵ for
    // these counts — so the density itself overflows f64. It is shifted by its
    // own maximum before exponentiating, which changes nothing about the CDF.
    let logs: Vec<f64> = (0..steps)
        .map(|index| {
            let rho = (index as f64 * spacing) as f32;
            log_density(&system, &counts, prior, &[rho], &flux, 1000.0)
        })
        .collect();
    let peak = logs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let mass: Vec<f64> = logs.iter().map(|value| (value - peak).exp()).collect();
    let total: f64 = mass.iter().sum();
    let mut want = [f32::NAN; 3];
    let targets = [0.158_655f64, 0.5, 0.841_345];
    let mut next = 0;
    let mut cumulative = 0.0;
    for (index, value) in mass.iter().enumerate() {
        cumulative += value / total;
        while next < targets.len() && cumulative >= targets[next] {
            want[next] = (index as f64 * spacing) as f32;
            next += 1;
        }
    }

    let mut column = chain.column(0);
    column.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let (low, high) = chain.interval();
    let median = column[column.len() / 2] as f32;
    for (label, got, want) in [
        ("16th", low[0], want[0]),
        ("median", median, want[1]),
        ("84th", high[0], want[2]),
    ] {
        assert!(
            (got - want).abs() < 0.01,
            "{label} percentile {got} vs brute force {want}"
        );
    }
    // An interval that filled the box would pass a coarse quantile check and
    // mean nothing, so the width is asserted too.
    assert!(
        high[0] - low[0] < 0.2,
        "the interval spans {} g cm⁻³",
        high[0] - low[0]
    );
}

#[test]
fn two_coupled_voxels_match_a_brute_force_posterior() {
    // Two voxels on one ray with different path lengths, under the same Huber
    // penalty A2 minimises: the ray constrains their sum and the penalty couples
    // them, so the marginals are neither Gaussian nor independent.
    let flux = generate_default();
    let system = system(2, 1, &[&[(0, 90.0), (1, 210.0)]]);
    let counts = lambda_at(&system, &[2.4, 2.8], &flux, 1000.0);
    let prior = FieldPrior {
        beta: 20.0,
        huber_eps: 0.05,
        rho_max: 4.0,
    };
    let problem = FieldProblem {
        system: &system,
        counts: Some(&counts),
        flux: &flux,
        fidelity: Fidelity::L0,
        exposure_s: 1000.0,
        params: ForwardParams::default(),
        prior,
    };
    let chain = sample(
        &problem,
        HmcConfig {
            steps: 3000,
            thin: 1,
            warmup: 800,
            ..HmcConfig::default()
        },
        0x51DE_0002,
    );
    let mean = chain.mean();
    let (low, high) = chain.interval();

    // Brute force on a 300 x 300 grid over the box, marginalised per voxel.
    let steps = 300usize;
    let spacing = 4.0 / (steps - 1) as f64;
    let mut logs = vec![0.0f64; steps * steps];
    let mut peak = f64::NEG_INFINITY;
    for row in 0..steps {
        for column in 0..steps {
            let rho = [
                (column as f64 * spacing) as f32,
                (row as f64 * spacing) as f32,
            ];
            let value = log_density(&system, &counts, prior, &rho, &flux, 1000.0);
            logs[row * steps + column] = value;
            if value > peak {
                peak = value;
            }
        }
    }
    // Shifted by the maximum for the same reason as the 1-D case: the density at
    // the mode is far above f64's range.
    let mut marginal = [vec![0.0f64; steps], vec![0.0f64; steps]];
    let mut total = 0.0f64;
    for row in 0..steps {
        for column in 0..steps {
            let value = (logs[row * steps + column] - peak).exp();
            marginal[0][column] += value;
            marginal[1][row] += value;
            total += value;
        }
    }
    for voxel in 0..2 {
        let mut want_mean = 0.0f64;
        for (index, value) in marginal[voxel].iter().enumerate() {
            want_mean += index as f64 * spacing * value / total;
        }
        let mut cumulative = 0.0;
        let mut want_low = f32::NAN;
        let mut want_high = f32::NAN;
        for (index, value) in marginal[voxel].iter().enumerate() {
            cumulative += value / total;
            if want_low.is_nan() && cumulative >= 0.158_655 {
                want_low = (index as f64 * spacing) as f32;
            }
            if want_high.is_nan() && cumulative >= 0.841_345 {
                want_high = (index as f64 * spacing) as f32;
            }
        }
        assert!(
            (f64::from(mean[voxel]) - want_mean).abs() < 0.03,
            "voxel {voxel}: mean {} vs brute force {want_mean}",
            mean[voxel]
        );
        assert!(
            (low[voxel] - want_low).abs() < 0.05,
            "voxel {voxel}: 16th {} vs brute force {want_low}",
            low[voxel]
        );
        assert!(
            (high[voxel] - want_high).abs() < 0.05,
            "voxel {voxel}: 84th {} vs brute force {want_high}",
            high[voxel]
        );
    }
}

#[test]
fn the_map_is_the_chains_own_marginals() {
    // The map is what #108's width criterion is measured on, so its numbers are
    // checked against a closed form rather than against the chain that produced
    // them: with no data and no penalty the target is the uniform box, whose σ
    // is `width/√12` and whose 16–84th interval is `[0.0635, 0.3365]`.
    let flux = generate_default();
    let system = system(2, 1, &[&[(0, 100.0)]]);
    let prior = FieldPrior::flat(0.4);
    let problem = FieldProblem {
        system: &system,
        counts: None,
        flux: &flux,
        fidelity: Fidelity::L0,
        exposure_s: 1000.0,
        params: ForwardParams::default(),
        prior,
    };
    let chain = sample(
        &problem,
        HmcConfig {
            steps: 8_000,
            thin: 2,
            warmup: 1_000,
            ..HmcConfig::default()
        },
        0x51DE_0004,
    );
    let map = SampledSigma::from_chain(&chain);
    assert_eq!(map.len(), 2);
    assert!(!map.is_empty());
    assert_eq!(map.frozen, 0);
    let uniform_sigma = 0.4 / 12.0f32.sqrt();
    for voxel in 0..2 {
        assert!(
            (map.sigma[voxel] - uniform_sigma).abs() < 0.02,
            "voxel {voxel}: σ {} for a uniform on [0, 0.4]",
            map.sigma[voxel]
        );
        assert!(
            (map.lower[voxel] - 0.0635).abs() < 0.035,
            "voxel {voxel}: 16th {} for a uniform on [0, 0.4]",
            map.lower[voxel]
        );
        assert!(
            (map.upper[voxel] - 0.3365).abs() < 0.035,
            "voxel {voxel}: 84th {} for a uniform on [0, 0.4]",
            map.upper[voxel]
        );
        // The map answers the coverage question itself, and it does not claim
        // an interval for a value outside the box.
        assert!(map.covers(voxel, 0.2));
        assert!(!map.covers(voxel, -0.1));
    }
}

#[test]
fn a_frozen_voxel_is_counted_rather_than_given_a_bar() {
    // Two draws that are identical in the second voxel and different in the
    // first. The second has no spread to divide by, and calling that a zero
    // uncertainty would be the over-confident answer this criterion exists to
    // catch.
    let chain = Chain {
        draws: vec![1.0, 2.0, 1.2, 2.0],
        voxels: 2,
        samples: 2,
        accepted: 0,
        trajectories: 0,
        step_size: 0.0,
        ms: -1.0,
    };
    let map = SampledSigma::from_chain(&chain);
    assert_eq!(map.frozen, 1);
    assert_eq!(map.sigma[1], 0.0);
    assert!(map.sigma[0] > 0.0);
}

#[test]
fn no_data_and_no_penalty_is_the_uniform_box() {
    // The target is then literally the prior, whose mean and quartiles are
    // known: a chain that has not mixed, or that is climbing a potential it
    // should be flat in, shows up as a shift rather than as noise.
    let flux = generate_default();
    let system = system(2, 1, &[&[(0, 100.0)]]);
    let prior = FieldPrior::flat(0.4);
    let problem = FieldProblem {
        system: &system,
        counts: None,
        flux: &flux,
        fidelity: Fidelity::L0,
        exposure_s: 1000.0,
        params: ForwardParams::default(),
        prior,
    };
    // The box is deliberately narrow. On a flat target the chain is a random
    // walk whose step settles two orders below the box, so a box four wide needs
    // more trajectories than this test is worth before a percentile holds still;
    // at 0.4 g cm⁻³ wide the same draws resolve them. The bands are the
    // seed-to-seed spread measured over six seeds, not chosen: the mean moved by
    // 0.021 and each percentile by 0.029.
    let chain = sample(
        &problem,
        HmcConfig {
            steps: 8_000,
            thin: 2,
            warmup: 1_000,
            ..HmcConfig::default()
        },
        0x51DE_0003,
    );
    let mean = chain.mean();
    let (low, high) = chain.interval();
    for voxel in 0..2 {
        assert!(
            (mean[voxel] - 0.2).abs() < 0.03,
            "voxel {voxel}: mean {} for a uniform on [0, 0.4]",
            mean[voxel]
        );
        assert!(
            (low[voxel] - 0.0635).abs() < 0.035,
            "voxel {voxel}: 16th {} for a uniform on [0, 0.4]",
            low[voxel]
        );
        assert!(
            (high[voxel] - 0.3365).abs() < 0.035,
            "voxel {voxel}: 84th {} for a uniform on [0, 0.4]",
            high[voxel]
        );
    }
}
