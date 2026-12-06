//! Event-level Monte Carlo against the forward model (A12, spec §5.10).
//!
//! The closed-form model says a ray cell sees `λ_i` counts. These tests draw muons
//! event by event — acceptance, energy from the differential spectrum, survival
//! against the opacity that cell actually crosses — and ask whether the
//! survivors' distribution across cells is the one `λ` predicts. A χ² test is the
//! right instrument because it fails both ways: a sampler that loses the shape,
//! and one that returns `λ` with no scatter at all.
//!
//! The opacity is measured by walking the grid with the DDA rather than by reading
//! the operator, so the event path and the forward path share the scene but not
//! the assembled `L`: a transposed or truncated operator cannot make both agree.

use umbra_core::{Grid2, GridAny};
use umbra_forward::{build_system_2d, expected, traverse_2d, ForwardParams, Scene2D, System};
use umbra_physics::{
    event_mc, generate_default, AngularBinning, Detector, EventConfig, Fidelity, Pose, RayBin,
    Tracks,
};

fn grid() -> Grid2 {
    // 8 m × 8 m at 0.5 m, centred on the origin.
    Grid2::new([16, 16], [-4.0, -4.0], 0.5)
}

fn detector() -> Detector {
    Detector {
        pose: Pose {
            position: [0.25, -9.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            up: [1.0, 0.0, 0.0],
        },
        area_m2: 1.0,
        eff: 1.0,
        binning: AngularBinning::Flat2D {
            min: -0.6,
            max: 0.6,
            bins: 16,
        },
        sigma_ang_mrad: 0.0,
        bg_rate_hz: 0.0,
    }
}

fn scene() -> Scene2D {
    Scene2D::new(grid(), vec![detector()])
}

fn density(scene: &Scene2D) -> Vec<f32> {
    // Bulk rock with a chamber cut out of it: the opacity differs per cell by
    // more than a constant, which is what makes the χ² sensitive to the shape.
    let grid = &scene.grid;
    let mut rho = vec![2.65f32; grid.cell_count()];
    for j in 0..grid.n[1] {
        for i in 0..grid.n[0] {
            let [x, y] = grid.centre(i, j);
            if (-1.5..=1.5).contains(&x) && (-0.5..=0.5).contains(&y) {
                rho[grid.index(i, j).expect("in bounds")] = 0.0;
            }
        }
    }
    rho
}

/// The event model's bins, and the opacity each crosses measured by traversal.
fn bins_and_opacity(scene: &Scene2D, system: &System, rho: &[f32]) -> (Vec<RayBin>, Vec<f32>) {
    let GridAny::Two(grid) = &system.grid else {
        panic!("2-D grid")
    };
    let bins: Vec<RayBin> = system
        .rays
        .iter()
        .map(|ray| RayBin {
            det: ray.det,
            origin: system
                .detector_pose(ray.det)
                .copied()
                .expect("every cell names a pose")
                .position,
            direction: [ray.zen.sin(), ray.zen.cos(), 0.0],
            k_scale: ray.k_scale,
        })
        .collect();
    let opacities = bins
        .iter()
        .map(|bin| {
            traverse_2d(
                grid,
                [bin.origin[0], bin.origin[1]],
                [bin.direction[0], bin.direction[1]],
                scene.max_path_m,
            )
            .iter()
            .map(|hit| rho[hit.index] * hit.length_m * 100.0)
            .sum::<f32>()
        })
        .collect();
    (bins, opacities)
}

/// Survival function of χ² for even `df`, by the finite Poisson-tail form.
fn chi2_sf(x: f64, df: usize) -> f64 {
    assert!(df > 0 && df.is_multiple_of(2), "even df required, got {df}");
    let a = df / 2;
    let y = 0.5 * x;
    if y <= 0.0 {
        return 1.0;
    }
    let mut term = 1.0f64;
    let mut sum = 1.0f64;
    for k in 1..a {
        term *= y / k as f64;
        sum += term;
    }
    (sum * (-y).exp()).clamp(0.0, 1.0)
}

/// Groups cells into bins of at least `min_expected` counts, by `λ` only.
fn pool(lambda: &[f32], min_expected: f64) -> Vec<Vec<usize>> {
    let mut bins: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut mass = 0.0;
    for (index, value) in lambda.iter().enumerate() {
        current.push(index);
        mass += f64::from(*value);
        if mass >= min_expected {
            bins.push(std::mem::take(&mut current));
            mass = 0.0;
        }
    }
    match bins.last_mut() {
        Some(last) => last.extend(current),
        None if !current.is_empty() => bins.push(current),
        None => {}
    }
    bins
}

/// Runs `events` muons and returns `(χ², df, survivors, cell counts)` against λ.
fn chi_square(events: usize, seed: u64) -> (f64, usize, usize, Vec<u32>) {
    let scene = scene();
    let system = build_system_2d(&scene);
    let rho = density(&scene);
    let flux = generate_default();
    let params = ForwardParams::default();
    let exposure = 3600.0f32;
    let expected = expected(&system, &rho, &flux, Fidelity::L1, exposure, &params);
    let (bins, opacities) = bins_and_opacity(&scene, &system, &rho);

    let tracks: Tracks = event_mc(
        &bins,
        &flux,
        &EventConfig {
            events,
            seed,
            scene_key: 5,
            ..EventConfig::default()
        },
        |index, _| opacities[index],
    );
    let counts = tracks.counts().to_vec();
    let total: f32 = counts.iter().map(|c| *c as f32).sum();
    assert!(
        total > 0.001 * events as f32,
        "only {total} survivors of {events} events: the sample cannot say anything"
    );

    // The sampler sets the shape; the flux normalisation, which it uses only as a
    // weight, sets the absolute rate. So the comparison matches the totals and
    // tests the distribution across cells — the part a generator can get wrong
    // while the closed-form model stays right.
    let lambda_total: f32 = expected.lambda.iter().sum();
    let predicted: Vec<f32> = expected
        .lambda
        .iter()
        .map(|value| value * total / lambda_total)
        .collect();

    let mut pooled = pool(&predicted, 5.0);
    // Even df is what the closed form needs; the bin count is a free choice of the
    // test, not of the sampler.
    if pooled.len().is_multiple_of(2) {
        let tail = pooled.pop().expect("at least one bin");
        pooled.last_mut().expect("a preceding bin").extend(tail);
    }
    let df = pooled.len() - 1;
    assert!(df >= 2, "too few bins: {}", pooled.len());
    let chi2: f64 = pooled
        .iter()
        .map(|bin| {
            let observed: f64 = bin.iter().map(|&i| f64::from(counts[i])).sum();
            let mu: f64 = bin.iter().map(|&i| f64::from(predicted[i])).sum();
            (observed - mu) * (observed - mu) / mu
        })
        .sum();
    (chi2, df, tracks.len(), counts)
}

#[test]
fn survivors_follow_lambda_at_a_hundred_thousand_events() {
    // Fast enough for the default suite; the million-event campaign below is the
    // number the issue's criterion is recorded against.
    let (chi2, df, survivors, _) = chi_square(100_000, 0x5EED);
    let p = chi2_sf(chi2, df);
    println!("event MC vs λ: 1e5 events, {survivors} survivors, χ² {chi2:.2} / {df}, p {p:.4}");
    assert!(
        p > 0.01,
        "χ² {chi2:.2} on {df} degrees of freedom gives p {p:.4}: the survivors do not follow λ"
    );
}

#[test]
#[ignore = "campaign: run with --release --ignored"]
fn survivors_follow_lambda_at_a_million_events() {
    let (chi2, df, survivors, counts) = chi_square(1_000_000, 0xE7E7);
    let p = chi2_sf(chi2, df);
    println!(
        "event MC vs λ: 1e6 events, {survivors} survivors over {} cells, χ² {chi2:.2} / {df}, p {p:.4}",
        counts.len()
    );
    assert!(
        p > 0.01,
        "χ² {chi2:.2} on {df} degrees of freedom gives p {p:.4}: the survivors do not follow λ"
    );
}

#[test]
fn the_sampling_is_deterministic_for_a_given_seed() {
    let scene = scene();
    let system = build_system_2d(&scene);
    let rho = density(&scene);
    let (bins, opacities) = bins_and_opacity(&scene, &system, &rho);
    let config = EventConfig {
        events: 20_000,
        seed: 42,
        scene_key: 9,
        ..EventConfig::default()
    };
    let flux = generate_default();
    let a = event_mc(&bins, &flux, &config, |index, _| opacities[index]);
    let b = event_mc(&bins, &flux, &config, |index, _| opacities[index]);
    assert_eq!(
        a.data(),
        b.data(),
        "tracks must be reproducible from the seed"
    );
    assert_eq!(a.counts(), b.counts());
    assert_eq!(a.generated(), 20_000);
}
