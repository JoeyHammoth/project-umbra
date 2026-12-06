//! Injection coverage of A7's posterior intervals.
//!
//! The question the bootstrap could not answer (#108) is whether the intervals a
//! method quotes cover the truth at the rate they claim. For the voxel Laplace
//! bars that rate was 7.1% against a nominal 68.27%. This test asks the same
//! question of the ensemble sampler on a parametric void: inject a known
//! ellipsoid, draw Poisson counts from its own model, sample, and count how often
//! the 16–84th percentile interval of each parameter contains the injected value.
//!
//! It is `#[ignore]` because one hundred datasets of chains is a measurement, not
//! a gate: it runs in release and prints its result rather than failing the suite
//! on a 2σ fluctuation. The assertion it does make is a floor wide enough to catch
//! a broken sampler, not to re-state the nominal rate.

use umbra_core::{Primitive, Quat};
use umbra_infer::chords::chord_len;
use umbra_infer::sampler::{sample, Config, Problem, Ray, DIMENSIONS};
use umbra_infer::{Bounds, VoidParams, VoidPrior};

const CONTRAST: f32 = 0.4;
const LAMBDA0: f32 = 1000.0;
const DATASETS: usize = 40;

/// xorshift64*, enough for toys.
struct Rng(u64);

impl Rng {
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

    /// Poisson draw: Knuth below 30, normal above it (to ~1% at these means).
    fn poisson(&mut self, mean: f64) -> u32 {
        if mean < 30.0 {
            let limit = (-mean).exp();
            let mut product = self.unit();
            let mut count = 0u32;
            while product > limit {
                count += 1;
                product *= self.unit();
            }
            count
        } else {
            (mean + mean.sqrt() * self.normal()).round().max(0.0) as u32
        }
    }
}

/// Two orthogonal beams, as in the unit tests.
fn beam(side: usize) -> Vec<Ray> {
    let mut rays = Vec::with_capacity(2 * side * side);
    for y in 0..side {
        for x in 0..side {
            let px = (x as f32 / (side - 1).max(1) as f32 - 0.5) * 3.0;
            let py = (y as f32 / (side - 1).max(1) as f32 - 0.5) * 3.0;
            rays.push(Ray {
                origin: [px, py, -2.0],
                dir: [0.0, 0.0, 1.0],
            });
            rays.push(Ray {
                origin: [-2.0, px, py],
                dir: [1.0, 0.0, 0.0],
            });
        }
    }
    rays
}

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

#[test]
#[ignore = "a measurement: run with --release -- --ignored --nocapture"]
fn injection_coverage_of_the_ensemble_intervals() {
    let rays = beam(10);
    let lambda0 = vec![LAMBDA0; rays.len()];
    let prior = VoidPrior {
        centre: [Bounds {
            min: -1.0,
            max: 1.0,
        }; 3],
        semi: [Bounds { min: 0.1, max: 0.8 }; 3],
        with_null_model: false,
    };
    let angles = Bounds {
        min: -0.2,
        max: 0.2,
    };

    let mut rng = Rng(0x00c0_ffee);
    let mut covered = 0usize;
    let mut total = 0usize;
    let mut converged = 0usize;

    for _ in 0..DATASETS {
        let truth = VoidParams {
            c: [
                (rng.unit() as f32 - 0.5) * 0.4,
                (rng.unit() as f32 - 0.5) * 0.4,
                (rng.unit() as f32 - 0.5) * 0.4,
            ],
            semi: [
                0.35 + rng.unit() as f32 * 0.15,
                0.35 + rng.unit() as f32 * 0.15,
                0.35 + rng.unit() as f32 * 0.15,
            ],
            angles: [
                (rng.unit() as f32 - 0.5) * 0.1,
                (rng.unit() as f32 - 0.5) * 0.1,
                (rng.unit() as f32 - 0.5) * 0.1,
            ],
        };
        let primitive = Primitive::Ellip {
            c: truth.c,
            semi: truth.semi,
            rot: euler_quat(truth.angles),
        };
        let counts: Vec<f32> = rays
            .iter()
            .map(|ray| {
                let length = chord_len(&primitive, ray.origin, ray.dir);
                rng.poisson(f64::from(LAMBDA0) * f64::from((CONTRAST * length).exp())) as f32
            })
            .collect();

        let problem = Problem {
            rays: &rays,
            lambda0: &lambda0,
            counts: &counts,
            contrast_per_m: CONTRAST,
            prior: prior.clone(),
            angles,
        };
        let ensemble = sample(
            &problem,
            Config {
                walkers: 2 * DIMENSIONS,
                steps: 400,
                burn_in: 200,
                stretch: 2.0,
                seed: rng.next(),
            },
        );
        let Some(summary) = ensemble.summary(&problem) else {
            continue;
        };
        converged += 1;
        for axis in 0..3 {
            for (interval, truth_value) in [
                (summary.centre[axis], truth.c[axis]),
                (summary.semi[axis], truth.semi[axis]),
            ] {
                total += 1;
                if f64::from(truth_value) >= f64::from(interval.min)
                    && f64::from(truth_value) <= f64::from(interval.max)
                {
                    covered += 1;
                }
            }
        }
    }

    let rate = covered as f64 / total as f64;
    println!(
        "A7 injection coverage: {covered}/{total} = {:.3} over {} datasets ({} converged)",
        rate, DATASETS, converged
    );
    assert!(
        rate > 0.4,
        "an interval that covers 40% of injections is not a posterior interval"
    );
}
