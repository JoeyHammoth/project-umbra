//! Visibility and resolution analysis (algorithm A10).
//!
//! Answers "what can this detector arrangement *not* see?" with three views: a
//! Fisher-information sensitivity map, a local point-spread function per voxel,
//! and the leading null-space modes. The sensitivity map is implemented here
//! because every other view is normalised against it.

use umbra_core::rng::Philox;
use umbra_core::Csr;
use umbra_forward::System;

/// Diagonal of the Fisher information matrix, one entry per voxel.
///
/// `F_jj = Σ_i L_ij² w_i` with per-ray weights
/// `w_i = (∂λ_i/∂X_i)² / λ_i`. Inverting the diagonal gives the Cramér–Rao
/// bound on each voxel's variance, which is the cheap error bar shown while a
/// full covariance is unavailable.
///
/// # Panics
///
/// Panics if `weights` does not have one entry per row of `l`.
pub fn fisher_diagonal(l: &Csr<f32>, weights: &[f32]) -> Vec<f32> {
    assert_eq!(
        weights.len(),
        l.nrows(),
        "one weight per ray cell (row of L)"
    );
    let ncols = l.ncols_hint();
    let mut f = vec![0.0f32; ncols];
    for (i, &w) in weights.iter().enumerate() {
        for (j, length) in l.row(i) {
            if j < ncols {
                f[j] += length * length * w;
            }
        }
    }
    f
}

/// Applies `A = Lᵀ W L + εI` to `x`.
fn normal_operator(l: &Csr<f32>, weights: &[f32], epsilon: f32, x: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0f32; x.len()];
    for (i, &w) in weights.iter().enumerate() {
        let mut dot = 0.0f64;
        for (j, length) in l.row(i) {
            dot += f64::from(length) * f64::from(x[j]);
        }
        let scaled = (w as f64 * dot) as f32;
        for (j, length) in l.row(i) {
            out[j] += length * scaled;
        }
    }
    for (value, x) in out.iter_mut().zip(x) {
        *value += epsilon * x;
    }
    out
}

fn dot(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum()
}

/// Solves `(Lᵀ W L + εI) x = b` by conjugate gradient.
fn cg_solve(l: &Csr<f32>, weights: &[f32], epsilon: f32, b: &[f32], iterations: usize) -> Vec<f32> {
    let mut x = vec![0.0f32; b.len()];
    let mut r = b.to_vec();
    let mut p = r.clone();
    let mut rs = dot(&r, &r);
    for _ in 0..iterations {
        let ap = normal_operator(l, weights, epsilon, &p);
        let denominator = dot(&p, &ap);
        if denominator <= 0.0 {
            break;
        }
        let alpha = (rs / denominator) as f32;
        for (x, p) in x.iter_mut().zip(&p) {
            *x += alpha * p;
        }
        for (r, ap) in r.iter_mut().zip(&ap) {
            *r -= alpha * ap;
        }
        let rs_next = dot(&r, &r);
        let beta = (rs_next / rs) as f32;
        for (p, r) in p.iter_mut().zip(&r) {
            *p = r + beta * *p;
        }
        rs = rs_next;
        if rs < 1e-20 {
            break;
        }
    }
    x
}

/// The local point-spread function of one voxel.
///
/// Column `j` of `(Lᵀ W L)⁻¹` is the response of the estimator at voxel `j` to a
/// unit perturbation in that voxel: its width is the resolution, and its
/// direction of elongation is the missing wedge. Solved by CG with a small
/// Tikhonov term so an unseen voxel returns a localised function instead of
/// diverging.
///
/// # Panics
///
/// Panics if `weights` is not one entry per row or `voxel` is out of range.
pub fn local_psf(
    l: &Csr<f32>,
    weights: &[f32],
    voxel: usize,
    iterations: usize,
    epsilon: f32,
) -> Vec<f32> {
    assert_eq!(weights.len(), l.nrows(), "one weight per ray cell");
    assert!(
        voxel < l.ncols_hint(),
        "voxel {voxel} outside {} columns",
        l.ncols_hint()
    );
    let mut rhs = vec![0.0f32; l.ncols_hint()];
    rhs[voxel] = 1.0;
    cg_solve(l, weights, epsilon.max(1e-8), &rhs, iterations)
}

/// Diagonal of `Lᵀ W L` by Hutchinson probing.
///
/// Each probe applies the operator to a Rademacher vector and averages
/// `z ⊙ (A z)`; the estimate is unbiased and needs no n² storage, which is the
/// point on a grid where the exact diagonal is already cheap but the full
/// covariance is not.
pub fn stochastic_diagonal(l: &Csr<f32>, weights: &[f32], probes: u32, seed: u64) -> Vec<f32> {
    assert_eq!(weights.len(), l.nrows(), "one weight per ray cell");
    let n = l.ncols_hint();
    let mut rng = Philox::new(seed, 0x7A_5D_1A_90_00_00_00_01);
    let mut diagonal = vec![0.0f32; n];
    for _ in 0..probes.max(1) {
        let z: Vec<f32> = (0..n)
            .map(|_| if rng.next_u32() & 1 == 0 { 1.0 } else { -1.0 })
            .collect();
        let az = normal_operator(l, weights, 0.0, &z);
        for ((diagonal, z), az) in diagonal.iter_mut().zip(&z).zip(&az) {
            *diagonal += z * az / probes.max(1) as f32;
        }
    }
    diagonal
}

/// One approximate eigenpair of `Lᵀ W L`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    /// Rayleigh quotient, the eigenvalue estimate.
    pub eigenvalue: f32,
    /// Unit eigenvector, one entry per voxel.
    pub vector: Vec<f32>,
}

/// The `k` smallest eigenmodes, by inverse iteration.
///
/// The smallest modes are the directions the data cannot see; a voxel no ray
/// touches appears as an eigenvalue near zero with its weight on that voxel.
/// Each vector is orthogonalised against the previous ones, so the modes are
/// distinct directions rather than the same one repeated.
pub fn smallest_modes(
    l: &Csr<f32>,
    weights: &[f32],
    k: usize,
    iterations: usize,
    seed: u64,
) -> Vec<Mode> {
    assert_eq!(weights.len(), l.nrows(), "one weight per ray cell");
    let n = l.ncols_hint();
    let mut rng = Philox::new(seed, 0x0B_5E_2A_11_00_00_00_02);
    let mut modes: Vec<Mode> = Vec::with_capacity(k);
    for _ in 0..k {
        let mut b: Vec<f32> = (0..n)
            .map(|_| if rng.next_u32() & 1 == 0 { 1.0 } else { -1.0 })
            .collect();
        let mut x = cg_solve(l, weights, 1e-6, &b, iterations);
        // Deflate the modes already found, twice, so rounding does not let one
        // direction come back as the next mode.
        for _ in 0..2 {
            for mode in &modes {
                let projection = dot(&x, &mode.vector) as f32;
                for (x, v) in x.iter_mut().zip(&mode.vector) {
                    *x -= projection * v;
                }
            }
        }
        // A mode that is zero after deflation means the space is exhausted; a
        // random restart keeps the loop from producing a NaN vector.
        if dot(&x, &x) < 1e-12 {
            b = (0..n)
                .map(|_| if rng.next_u32() & 1 == 0 { 1.0 } else { -1.0 })
                .collect();
            x = cg_solve(l, weights, 1e-6, &b, iterations);
        }
        let norm = dot(&x, &x).sqrt() as f32;
        if norm <= 0.0 || !norm.is_finite() {
            continue;
        }
        for value in &mut x {
            *value /= norm;
        }
        let ax = normal_operator(l, weights, 0.0, &x);
        modes.push(Mode {
            eigenvalue: dot(&x, &ax) as f32,
            vector: x,
        });
    }
    modes.sort_by(|a, b| a.eigenvalue.total_cmp(&b.eigenvalue));
    modes
}

/// One bin of an angular coverage rose: a direction and how many rays pass
/// through a voxel along it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoverageBin {
    /// Azimuth, in radians.
    pub az: f32,
    /// Zenith, in radians.
    pub zen: f32,
    /// Fraction of the total ray weight in this direction, in `[0, 1]`.
    pub weight: f32,
}

/// The directions through one voxel; empty bins are the missing wedge.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverageRose {
    /// The voxel this rose describes.
    pub voxel: usize,
    /// Bins, sorted by descending weight.
    pub bins: Vec<CoverageBin>,
}

impl CoverageRose {
    /// Bins as three flat arrays, the shape a renderer transfers.
    pub fn to_arrays(&self) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let mut az = Vec::with_capacity(self.bins.len());
        let mut zen = Vec::with_capacity(self.bins.len());
        let mut weight = Vec::with_capacity(self.bins.len());
        for bin in &self.bins {
            az.push(bin.az);
            zen.push(bin.zen);
            weight.push(bin.weight);
        }
        (az, zen, weight)
    }
}

/// Accumulates the directions that see one voxel into an angular rose.
///
/// Weight is the path length times the ray's acceptance, so a long grazing ray
/// counts for more than a short one: the question is how much information the
/// voxel receives from each direction, not how many rows mention it.
///
/// # Panics
///
/// Panics if `voxel` is outside the system's grid.
pub fn coverage_rose(system: &System, voxel: usize) -> CoverageRose {
    assert!(
        voxel < system.voxel_count(),
        "voxel {voxel} outside {} voxels",
        system.voxel_count()
    );
    // 0.05 rad bins: finer than any 2-D detector's own binning, so the rose does
    // not invent resolution the instrument does not have.
    const BIN: f32 = 0.05;
    let mut bins: Vec<CoverageBin> = Vec::new();
    let mut total = 0.0f32;
    for (row, ray) in system.rays.iter().enumerate() {
        for (j, length) in system.l.row(row) {
            if j != voxel {
                continue;
            }
            let weight = length.abs() * ray.k_scale.abs();
            if weight <= 0.0 {
                continue;
            }
            total += weight;
            let az = (ray.az / BIN).round() * BIN;
            let zen = (ray.zen / BIN).round() * BIN;
            match bins
                .iter_mut()
                .find(|bin| (bin.az - az).abs() < 1e-6 && (bin.zen - zen).abs() < 1e-6)
            {
                Some(bin) => bin.weight += weight,
                None => bins.push(CoverageBin { az, zen, weight }),
            }
        }
    }
    if total > 0.0 {
        for bin in &mut bins {
            bin.weight /= total;
        }
    }
    bins.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    CoverageRose { voxel, bins }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fisher_diagonal_squares_the_path_lengths() {
        // Row 0 passes voxel 0 for 100 cm, row 1 passes it for 50 cm;
        // both weigh 0.25.
        let l = Csr::new(vec![0, 1, 2], vec![0, 0], vec![100.0, 50.0]);
        let f = fisher_diagonal(&l, &[0.25, 0.25]);
        assert_eq!(f.len(), 1);
        assert!((f[0] - (10_000.0 + 2_500.0) * 0.25).abs() < 1e-3);
    }

    #[test]
    fn zero_weights_give_zero_information() {
        let l = Csr::new(vec![0, 1], vec![0], vec![42.0]);
        assert_eq!(fisher_diagonal(&l, &[0.0]), vec![0.0]);
    }

    use umbra_core::{Grid2, GridAny};
    use umbra_forward::{build_system_2d, RayCell, Scene2D};
    use umbra_physics::{AngularBinning, Detector, Pose};

    /// A system over `n` voxels with the given rows of `(voxel, path)`.
    fn system(n: usize, rows: &[&[(usize, f32)]]) -> System {
        let mut indptr = vec![0u32];
        let mut indices = Vec::new();
        let mut data = Vec::new();
        for row in rows {
            for (voxel, path) in row.iter() {
                indices.push(*voxel as u32);
                data.push(*path);
            }
            indptr.push(indices.len() as u32);
        }
        System {
            l: Csr::new(indptr, indices, data),
            rays: (0..rows.len())
                .map(|_| RayCell {
                    det: 0,
                    zen: 0.0,
                    az: 0.0,
                    k_scale: 1.0,
                })
                .collect(),
            grid: GridAny::Two(Grid2::new([n as u32, 1], [0.0, 0.0], 1.0)),
            poses: Vec::new(),
        }
    }

    fn detector(zen: f32) -> Detector {
        Detector {
            pose: Pose {
                position: [-9.0, 0.0, 0.0],
                normal: [1.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
            },
            area_m2: 1.0,
            eff: 1.0,
            binning: AngularBinning::Flat2D {
                min: zen - 0.3,
                max: zen + 0.3,
                bins: 12,
            },
            sigma_ang_mrad: 0.0,
            bg_rate_hz: 0.0,
        }
    }

    fn slice_scene(zen: f32) -> Scene2D {
        Scene2D::new(Grid2::new([16, 16], [-4.0, -4.0], 0.5), vec![detector(zen)])
    }

    fn second_moment(field: &[f32], grid: &Grid2) -> (f32, f32, f32) {
        // An inverse solution has negative lobes; a width is a property of the
        // response's magnitude, not of its signed sum.
        let total: f32 = field.iter().map(|value| value.abs()).sum();
        let mut mx = 0.0;
        let mut my = 0.0;
        for j in 0..grid.n[1] {
            for i in 0..grid.n[0] {
                let [x, y] = grid.centre(i, j);
                let w = field[grid.index(i, j).expect("in bounds")].abs();
                mx += w * x;
                my += w * y;
            }
        }
        mx /= total;
        my /= total;
        let mut vx = 0.0;
        let mut vy = 0.0;
        for j in 0..grid.n[1] {
            for i in 0..grid.n[0] {
                let [x, y] = grid.centre(i, j);
                let w = field[grid.index(i, j).expect("in bounds")].abs();
                vx += w * (x - mx) * (x - mx);
                vy += w * (y - my) * (y - my);
            }
        }
        (vx / total, vy / total, total)
    }

    #[test]
    fn the_local_psf_peaks_at_its_own_voxel() {
        // A chain: each ray sees two adjacent voxels. The inverse of the normal
        // operator is peaked where the impulse was placed.
        let s = system(
            4,
            &[
                &[(0, 1.0), (1, 1.0)],
                &[(1, 1.0), (2, 1.0)],
                &[(2, 1.0), (3, 1.0)],
            ],
        );
        let weights = [1.0f32, 1.0, 1.0];
        let psf = local_psf(&s.l, &weights, 1, 200, 1e-9);
        let peak = psf
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(index, _)| index)
            .expect("non-empty");
        assert_eq!(peak, 1, "psf = {psf:?}");
    }

    #[test]
    fn the_psf_is_wider_across_the_missing_wedge() {
        // One side only: rays travel along x, so the resolution along x is worse
        // than along y. A psf that came back isotropic is not resolving anything.
        let system = build_system_2d(&slice_scene(std::f32::consts::FRAC_PI_2));
        let weights = vec![1.0f32; system.ray_count()];
        let grid = match &system.grid {
            GridAny::Two(grid) => grid.clone(),
            _ => panic!("2-D grid"),
        };
        let centre = grid.index(8, 8).expect("in bounds");
        let psf = local_psf(&system.l, &weights, centre, 400, 1e-3);
        let (vx, vy, total) = second_moment(&psf, &grid);
        assert!(total.abs() > 0.0, "empty psf");
        assert!(
            vx > vy * 1.5,
            "widths x {vx:.3} y {vy:.3}: the missing wedge is along x"
        );
    }

    #[test]
    fn stochastic_diagonal_agrees_with_the_exact_diagonal() {
        // 30 voxels, 24 rays, three distinct entries each at varying lengths.
        // (A repeated column would make the hand-written diagonal disagree with
        // the matrix the product actually forms; canonical CSR has no repeats.)
        let mut rows: Vec<Vec<(usize, f32)>> = Vec::new();
        for row in 0..24 {
            rows.push(vec![
                (row % 30, 1.0 + 0.1 * row as f32),
                ((row + 1) % 30, 0.5),
                ((row + 2) % 30, 0.25),
            ]);
        }
        let borrowed: Vec<&[(usize, f32)]> = rows.iter().map(|row| row.as_slice()).collect();
        let s = system(30, &borrowed);
        let weights: Vec<f32> = (0..24).map(|i| 0.5 + 0.01 * i as f32).collect();
        let exact = fisher_diagonal(&s.l, &weights);
        let estimate = stochastic_diagonal(&s.l, &weights, 4000, 0x5EED);
        for (a, b) in exact.iter().zip(&estimate) {
            if *a > 0.5 {
                let relative = ((a - b) / a).abs();
                assert!(relative < 0.10, "exact {a} estimate {b}");
            }
        }
    }

    #[test]
    fn an_unseen_voxel_is_the_smallest_mode() {
        // Only voxels 0 and 1 are touched; voxel 2 is invisible. Its zero-length
        // entry is what makes the CSR carry a third column at all.
        let s = system(
            3,
            &[
                &[(0, 1.0), (1, 1.0), (2, 0.0)],
                &[(0, 1.0), (1, 1.0), (2, 0.0)],
            ],
        );
        let modes = smallest_modes(&s.l, &[1.0, 1.0], 1, 200, 0x00DEu64);
        let mode = modes.first().expect("one mode");
        assert!(
            mode.eigenvalue.abs() < 1e-3,
            "eigenvalue {}",
            mode.eigenvalue
        );
        assert!(
            mode.vector[2].abs() > 0.8,
            "mode weight on the unseen voxel: {:?}",
            mode.vector
        );
    }

    #[test]
    fn the_rose_normalises_and_names_its_directions() {
        let mut s = system(2, &[&[(0, 2.0)], &[(0, 1.0)], &[(1, 1.0)]]);
        s.rays[0].zen = 0.1;
        s.rays[1].zen = 0.1;
        s.rays[2].zen = 0.5;
        let rose = coverage_rose(&s, 0);
        assert_eq!(rose.voxel, 0);
        assert_eq!(rose.bins.len(), 1, "two rays share a direction");
        assert!((rose.bins[0].weight - 1.0).abs() < 1e-5);
        let (az, zen, weight) = rose.to_arrays();
        assert_eq!(az.len(), 1);
        assert_eq!(zen.len(), 1);
        assert_eq!(weight.len(), 1);
        let empty = coverage_rose(&s, 1);
        assert!((empty.bins.iter().map(|b| b.weight).sum::<f32>() - 1.0).abs() < 1e-5);
        let unseen = system(3, &[&[(0, 1.0)]]);
        assert!(coverage_rose(&unseen, 2).bins.is_empty());
    }

    #[test]
    #[ignore = "timing: run with --release --ignored"]
    fn one_psf_fits_in_fifty_milliseconds() {
        let system = build_system_2d(&slice_scene(std::f32::consts::FRAC_PI_2));
        let weights = vec![1.0f32; system.ray_count()];
        let started = std::time::Instant::now();
        for voxel in [80usize, 100, 120, 140] {
            let _ = local_psf(&system.l, &weights, voxel, 400, 1e-6);
        }
        let per_voxel = started.elapsed().as_secs_f64() / 4.0;
        assert!(per_voxel < 0.050, "{:.1} ms per psf", per_voxel * 1000.0);
    }
}
