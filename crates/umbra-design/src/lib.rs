//! Experimental design (algorithm A9): where should the next detector go?
//!
//! Log-likelihood ratios add across independent detectors, and the utility
//! `f(x) = 1 − exp(−x/κ)` is concave and increasing. Composing them gives a
//! monotone submodular objective, so greedy placement is within `1 − 1/e` of the
//! optimal set — the guarantee the "Suggest next detector" button relies on.

use umbra_core::Grid2;
use umbra_forward::{build_system_2d, expected, ForwardParams, Scene2D, System};
use umbra_physics::{AngularBinning, Detector, Fidelity, FluxTable, Pose};
use umbra_stats::{asimov_significance, time_to_five_sigma};

/// A place a detector could be installed, with the directions it would accept.
#[derive(Debug, Clone, PartialEq)]
pub struct CandidatePose {
    /// Position and orientation.
    pub pose: Pose,
    /// Angular binning it would use.
    pub binning: AngularBinning,
    /// Active area, in m².
    pub area_m2: f32,
    /// Detection efficiency in `[0, 1]`.
    pub eff: f32,
}
impl CandidatePose {
    fn detector(&self) -> Detector {
        Detector {
            pose: self.pose,
            area_m2: self.area_m2,
            eff: self.eff,
            binning: self.binning,
            sigma_ang_mrad: 0.0,
            bg_rate_hz: 0.0,
        }
    }
}

/// How a placement's statistic is turned into one number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UtilityRule {
    /// Prior-weighted expected utility, the submodular objective.
    Expected,
    /// The worst hypothesis's utility: an E-optimal-style hedge for a designer
    /// who does not trust the prior weights.
    WorstCase,
}

/// One void hypothesis: the density field it implies and its prior weight.
#[derive(Debug, Clone, PartialEq)]
pub struct VoidHypothesis {
    /// Density on the same grid as the baseline, in g cm⁻³.
    pub density: Vec<f32>,
    /// Prior probability among the hypotheses considered.
    pub prior_weight: f32,
}

/// A design problem: a scene, the fields a void could produce, and the
/// instrument parameters a candidate would be evaluated at.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignScene<'a> {
    /// Grid, ray budget and the geometry candidates are placed into.
    pub scene: &'a Scene2D,
    /// Density with no void, one entry per voxel.
    pub baseline: Vec<f32>,
    /// The void hypotheses.
    pub hypotheses: Vec<VoidHypothesis>,
    /// Flux table the forward model interpolates.
    pub flux: &'a FluxTable,
    /// Fidelity the design is evaluated at.
    pub fidelity: Fidelity,
    /// Exposure the `Z` values are quoted at, in seconds.
    pub exposure_s: f32,
    /// Forward-model parameters.
    pub params: ForwardParams,
    /// Utility saturation scale κ.
    pub kappa: f32,
    /// Expected utility (submodular) or the worst-case hedge.
    pub rule: UtilityRule,
}

/// A greedy placement and the numbers behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignPlan {
    /// Candidate indices, in the order greedy chose them.
    pub picks: Vec<usize>,
    /// Utility gained by each pick, in order.
    pub gains: Vec<f32>,
    /// Utility of the chosen set.
    pub utility: f32,
    /// Summed `Z²` per hypothesis over the chosen set.
    pub z_squared: Vec<f32>,
}

impl DesignPlan {
    /// Median `5σ` exposure for one hypothesis, from the summed statistic.
    ///
    /// `Z²` is linear in exposure, so this is the same forecast the design tab
    /// quotes; `None` when the placement sees no signal.
    pub fn time_to_five_sigma(&self, hypothesis: usize, exposure_s: f32) -> Option<f32> {
        let ts = *self.z_squared.get(hypothesis)?;
        time_to_five_sigma(exposure_s, ts.sqrt())
    }
}

/// Utility of summed test statistics under the hypothesis prior.
///
/// # Panics
///
/// Panics if the weights and statistics differ in length.
pub fn utility(prior_weights: &[f32], ts: &[f32], kappa: f32) -> f32 {
    utility_with(UtilityRule::Expected, prior_weights, ts, kappa)
}

/// [`utility`] with the rule chosen explicitly.
pub fn utility_with(rule: UtilityRule, prior_weights: &[f32], ts: &[f32], kappa: f32) -> f32 {
    assert_eq!(
        prior_weights.len(),
        ts.len(),
        "one prior weight per hypothesis"
    );
    match rule {
        UtilityRule::Expected => prior_weights
            .iter()
            .zip(ts)
            .map(|(weight, ts)| weight * saturating_utility(*ts, kappa))
            .sum(),
        // The worst case is over hypotheses with non-zero prior weight: a
        // hypothesis the prior rules out cannot constrain a design.
        UtilityRule::WorstCase => prior_weights
            .iter()
            .zip(ts)
            .filter(|(weight, _)| **weight > 0.0)
            .map(|(_, ts)| saturating_utility(*ts, kappa))
            .fold(f32::INFINITY, f32::min),
    }
}

impl DesignScene<'_> {
    /// `Z²` a candidate would add for each hypothesis, in candidate-major order.
    ///
    /// One system is built per candidate and evaluated against every hypothesis,
    /// because the expensive part is the ray traversal, not the forward model.
    pub fn statistics(&self, candidates: &[CandidatePose]) -> Vec<Vec<f32>> {
        candidates
            .iter()
            .map(|candidate| {
                let system = self.system_for(candidate);
                let null = expected(
                    &system,
                    &self.baseline,
                    self.flux,
                    self.fidelity,
                    self.exposure_s,
                    &self.params,
                )
                .lambda;
                self.hypotheses
                    .iter()
                    .map(|hypothesis| {
                        let signal = expected(
                            &system,
                            &hypothesis.density,
                            self.flux,
                            self.fidelity,
                            self.exposure_s,
                            &self.params,
                        )
                        .lambda;
                        let z = asimov_significance(&null, &signal);
                        z * z
                    })
                    .collect()
            })
            .collect()
    }

    /// Greedy placement over `candidates`, choosing `picks` detectors.
    ///
    /// The returned gains are the marginal utilities greedy maximised, so a
    /// caller can animate the same quantity the guarantee is about.
    pub fn plan(&self, candidates: &[CandidatePose], picks: usize) -> DesignPlan {
        let statistics = self.statistics(candidates);
        let weights: Vec<f32> = self.hypotheses.iter().map(|h| h.prior_weight).collect();
        let mut chosen: Vec<usize> = Vec::new();
        let mut gains = Vec::new();
        let mut sums = vec![0.0f32; weights.len()];
        while chosen.len() < picks.min(candidates.len()) {
            let mut best: Option<(usize, f32)> = None;
            for (index, per_hypothesis) in statistics.iter().enumerate() {
                if chosen.contains(&index) {
                    continue;
                }
                let trial: Vec<f32> = sums
                    .iter()
                    .zip(per_hypothesis)
                    .map(|(sum, z2)| sum + z2)
                    .collect();
                let gain = utility_with(self.rule, &weights, &trial, self.kappa)
                    - utility_with(self.rule, &weights, &sums, self.kappa);
                if best.is_none_or(|(_, current)| gain > current) {
                    best = Some((index, gain));
                }
            }
            let Some((index, gain)) = best else { break };
            for (sum, z2) in sums.iter_mut().zip(&statistics[index]) {
                *sum += z2;
            }
            chosen.push(index);
            gains.push(gain);
        }
        DesignPlan {
            utility: utility_with(self.rule, &weights, &sums, self.kappa),
            picks: chosen,
            gains,
            z_squared: sums,
        }
    }

    fn system_for(&self, candidate: &CandidatePose) -> System {
        let scene = Scene2D {
            grid: self.scene.grid.clone(),
            detectors: vec![candidate.detector()],
            max_path_m: self.scene.max_path_m,
        };
        build_system_2d(&scene)
    }
}

/// One hypothesis in the design's prior over voids, with its prior weight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hypothesis {
    /// Prior probability of this hypothesis among all hypotheses considered.
    pub prior_weight: f32,
    /// Expected Asimov test statistic for one detector already in place, as a
    /// function of exposure. Precomputed so utility evaluation is cheap.
    pub ts_at_reference_exposure: f32,
}

/// Saturating utility `f(x) = 1 − exp(−x/κ)`.
///
/// `kappa` sets the signal scale at which extra exposure stops buying much.
pub fn saturating_utility(x: f32, kappa: f32) -> f32 {
    if kappa <= 0.0 {
        return if x > 0.0 { 1.0 } else { 0.0 };
    }
    -(-x / kappa).exp_m1()
}

/// Expected utility of a candidate configuration under the hypothesis prior.
///
/// `ts_per_hypothesis` holds the summed Asimov statistic each hypothesis would
/// accrue from the configuration being evaluated.
pub fn expected_utility(hypotheses: &[Hypothesis], ts_per_hypothesis: &[f32], kappa: f32) -> f32 {
    assert_eq!(
        hypotheses.len(),
        ts_per_hypothesis.len(),
        "one test statistic per hypothesis"
    );
    hypotheses
        .iter()
        .zip(ts_per_hypothesis)
        .map(|(h, ts)| h.prior_weight * saturating_utility(*ts, kappa))
        .sum()
}

/// Greedy selection order over candidate indices, given a utility oracle.
///
/// `marginal_utility(&[chosen], candidate)` must return the increase in utility
/// from adding `candidate` to `chosen`. Greedy ordering is what makes the
/// submodular guarantee meaningful; the returned order is what the UI animates.
pub fn greedy_order<F>(n_candidates: usize, max_picks: usize, mut marginal_utility: F) -> Vec<usize>
where
    F: FnMut(&[usize], usize) -> f32,
{
    let mut chosen = Vec::with_capacity(max_picks.min(n_candidates));
    while chosen.len() < max_picks.min(n_candidates) {
        let mut best: Option<(usize, f32)> = None;
        for candidate in 0..n_candidates {
            if chosen.contains(&candidate) {
                continue;
            }
            let gain = marginal_utility(&chosen, candidate);
            if best.is_none_or(|(_, b)| gain > b) {
                best = Some((candidate, gain));
            }
        }
        match best {
            Some((index, _)) => chosen.push(index),
            None => break,
        }
    }
    chosen
}

/// Candidate detector positions for the browser design task.
///
/// `count` positions evenly spaced along the bottom edge of the grid, one voxel
/// below it. The 2-D builder's `Flat2D` fan is measured from the global `+y`
/// direction (see [`umbra_forward::build_system_2d`]), so candidates sit below
/// the scene and look up: each normal points into the grid and each fan covers
/// `±0.5 rad` in 16 bins at 1 m² and unit efficiency.
///
/// # Panics
///
/// Panics if `count` is zero.
pub fn edge_candidates(scene: &Scene2D, count: usize) -> Vec<CandidatePose> {
    assert!(count > 0, "at least one candidate");
    let grid = &scene.grid;
    let width = grid.n[0] as f32 * grid.h_m;
    let y = grid.origin[1] - grid.h_m;
    (0..count)
        .map(|index| {
            let x = grid.origin[0] + width * (index as f32 + 0.5) / count as f32;
            CandidatePose {
                pose: Pose {
                    position: [x, y, 0.0],
                    normal: [0.0, 1.0, 0.0],
                    up: [1.0, 0.0, 0.0],
                },
                binning: AngularBinning::Flat2D {
                    min: -0.5,
                    max: 0.5,
                    bins: 16,
                },
                area_m2: 1.0,
                eff: 1.0,
            }
        })
        .collect()
}

/// The three-void prior for the browser design task.
///
/// Three circular voids of radius two voxels on the grid's mid-line at 25%, 50%
/// and 75% of its width, each removing `rho_bulk` from the baseline field
/// (clamped at zero), with equal prior weight. A void hypothesis is an absolute
/// density field on the same grid, which is the shape [`VoidHypothesis`] takes.
///
/// # Panics
///
/// Panics if `baseline` does not cover the grid.
pub fn survey_hypotheses(grid: &Grid2, baseline: &[f32], rho_bulk: f32) -> Vec<VoidHypothesis> {
    assert_eq!(
        baseline.len(),
        grid.cell_count(),
        "the baseline must have one entry per voxel"
    );
    let width = grid.n[0] as f32 * grid.h_m;
    let mid_y = grid.origin[1] + 0.5 * grid.n[1] as f32 * grid.h_m;
    let radius = 2.0 * grid.h_m;
    [0.25f32, 0.5, 0.75]
        .into_iter()
        .map(|fraction| {
            let centre = [grid.origin[0] + width * fraction, mid_y];
            let mut density = baseline.to_vec();
            for j in 0..grid.n[1] {
                for i in 0..grid.n[0] {
                    let [x, y] = grid.centre(i, j);
                    let dx = x - centre[0];
                    let dy = y - centre[1];
                    if dx * dx + dy * dy <= radius * radius {
                        let index = grid.index(i, j).expect("in bounds");
                        density[index] = (density[index] - rho_bulk).max(0.0);
                    }
                }
            }
            VoidHypothesis {
                density,
                prior_weight: 1.0 / 3.0,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utility_is_monotone_and_saturates() {
        assert_eq!(saturating_utility(0.0, 1.0), 0.0);
        assert!(saturating_utility(1.0, 1.0) > saturating_utility(0.5, 1.0));
        assert!(saturating_utility(50.0, 1.0) > 0.99);
    }

    #[test]
    fn expected_utility_weights_hypotheses() {
        let hypotheses = [
            Hypothesis {
                prior_weight: 0.5,
                ts_at_reference_exposure: 0.0,
            },
            Hypothesis {
                prior_weight: 0.5,
                ts_at_reference_exposure: 0.0,
            },
        ];
        assert_eq!(expected_utility(&hypotheses, &[0.0, 0.0], 1.0), 0.0);
        assert!(expected_utility(&hypotheses, &[1.0, 1.0], 1.0) > 0.5);
    }

    #[test]
    fn edge_candidates_spread_across_the_bottom_edge() {
        let scene = Scene2D::new(Grid2::new([16, 16], [-4.0, -4.0], 0.5), Vec::new());
        let candidates = edge_candidates(&scene, 5);
        assert_eq!(candidates.len(), 5);
        for (index, candidate) in candidates.iter().enumerate() {
            assert_eq!(candidate.pose.position[1], -4.5, "one voxel below the grid");
            let expected_x = -4.0 + 8.0 * (index as f32 + 0.5) / 5.0;
            assert!((candidate.pose.position[0] - expected_x).abs() < 1e-5);
            assert_eq!(candidate.pose.normal, [0.0, 1.0, 0.0]);
            assert_eq!(candidate.area_m2, 1.0);
            assert_eq!(candidate.eff, 1.0);
        }
        assert_eq!(edge_candidates(&scene, 5), candidates, "deterministic");
    }

    #[test]
    fn survey_hypotheses_carve_three_equal_voids() {
        let grid = Grid2::new([16, 16], [-4.0, -4.0], 0.5);
        let baseline = uniform(2.65);
        let hypotheses = survey_hypotheses(&grid, &baseline, 2.65);
        assert_eq!(hypotheses.len(), 3);
        for (index, fraction) in [0.25f32, 0.5, 0.75].into_iter().enumerate() {
            let hypothesis = &hypotheses[index];
            assert_eq!(hypothesis.density.len(), baseline.len());
            assert!((hypothesis.prior_weight - 1.0 / 3.0).abs() < 1e-6);
            let centre = [grid.origin[0] + 8.0 * fraction, 0.0];
            // The voxel nearest each centre lies inside the two-voxel radius and
            // loses the bulk density; a corner voxel stays dense.
            let mut carved = 0usize;
            for j in 0..grid.n[1] {
                for i in 0..grid.n[0] {
                    let [x, y] = grid.centre(i, j);
                    let dx = x - centre[0];
                    let dy = y - centre[1];
                    let value = hypothesis.density[grid.index(i, j).expect("in bounds")];
                    if dx * dx + dy * dy <= 1.0 {
                        assert_eq!(value, 0.0);
                        carved += 1;
                    } else if dx * dx + dy * dy > 4.0 {
                        assert_eq!(value, 2.65);
                    }
                }
            }
            assert!(carved > 0, "each hypothesis removes some density");
        }
    }

    #[test]
    fn greedy_picks_the_highest_marginal_gain_first() {
        let gains = [0.1f32, 0.7, 0.4];
        let order = greedy_order(3, 2, |_, candidate| gains[candidate]);
        assert_eq!(order, vec![1, 2]);
    }

    use umbra_physics::generate_default;

    fn grid() -> Grid2 {
        Grid2::new([16, 16], [-4.0, -4.0], 0.5)
    }

    fn uniform(value: f32) -> Vec<f32> {
        // The grid is 16 × 16 = 256 voxels.
        vec![value; 256]
    }

    fn with_void(mut field: Vec<f32>, centre: [f32; 2]) -> Vec<f32> {
        let grid = grid();
        for j in 0..grid.n[1] {
            for i in 0..grid.n[0] {
                let [x, y] = grid.centre(i, j);
                if (x - centre[0]).abs() <= 1.0 && (y - centre[1]).abs() <= 1.0 {
                    field[grid.index(i, j).expect("in bounds")] = 0.0;
                }
            }
        }
        field
    }

    fn candidate(x: f32, y: f32) -> CandidatePose {
        CandidatePose {
            pose: Pose {
                position: [x, y, 0.0],
                normal: [0.0, 1.0, 0.0],
                up: [1.0, 0.0, 0.0],
            },
            binning: AngularBinning::Flat2D {
                min: -0.5,
                max: 0.5,
                bins: 8,
            },
            area_m2: 1.0,
            eff: 1.0,
        }
    }

    fn candidates() -> Vec<CandidatePose> {
        // Six positions around the grid edge; the fan points along +y, so the
        // bottom row looks through the scene and the top row looks out of it.
        vec![
            candidate(-3.75, -4.5),
            candidate(-1.25, -4.5),
            candidate(1.25, -4.5),
            candidate(3.75, -4.5),
            candidate(-2.5, -4.5),
            candidate(2.5, -4.5),
        ]
    }

    fn scene_2d() -> Scene2D {
        Scene2D {
            grid: grid(),
            detectors: Vec::new(),
            max_path_m: 12.0,
        }
    }

    #[test]
    fn a_concave_utility_is_submodular_on_random_statistics() {
        // Diminishing returns, as the guarantee assumes: adding the same detector
        // to a larger set can never buy more than adding it to a subset.
        let kappa = 2.0f32;
        let weights = [0.4f32, 0.35, 0.25];
        let mut state = 0x9E37_79B9u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 16_777_216.0 * 20.0
        };
        for _ in 0..200 {
            let candidate_ts: Vec<f32> = (0..3).map(|_| next()).collect();
            let subset: Vec<f32> = (0..3).map(|_| next()).collect();
            let superset: Vec<f32> = subset.iter().map(|value| value + next()).collect();
            let gain = |base: &[f32]| {
                let before = utility(&weights, base, kappa);
                let after = utility(
                    &weights,
                    &base
                        .iter()
                        .zip(&candidate_ts)
                        .map(|(b, c)| b + c)
                        .collect::<Vec<_>>(),
                    kappa,
                );
                after - before
            };
            assert!(
                gain(&subset) >= gain(&superset) - 1e-6,
                "marginal gain rose with the set: {} -> {}",
                gain(&subset),
                gain(&superset)
            );
        }
    }

    #[test]
    fn the_worst_case_rule_is_not_the_expected_one() {
        let weights = [0.9f32, 0.1];
        let ts = [100.0f32, 0.0];
        assert!(utility(&weights, &ts, 1.0) > 0.5);
        assert_eq!(
            utility_with(UtilityRule::WorstCase, &weights, &ts, 1.0),
            0.0,
            "the low-weight hypothesis binds the worst case"
        );
    }

    #[test]
    fn greedy_is_within_one_minus_one_over_e_of_brute_force() {
        let weights = [0.5f32, 0.3, 0.2];
        let statistics = [
            vec![8.0f32, 1.0, 0.0],
            vec![5.0, 4.0, 1.0],
            vec![1.0, 6.0, 2.0],
            vec![0.5, 0.5, 9.0],
            vec![2.0, 2.0, 2.0],
            vec![3.0, 0.2, 0.2],
        ];
        let kappa = 4.0f32;
        let set_utility = |picks: &[usize]| {
            let sums: Vec<f32> = (0..weights.len())
                .map(|h| picks.iter().map(|&c| statistics[c][h]).sum())
                .collect();
            utility(&weights, &sums, kappa)
        };
        let order = greedy_order(statistics.len(), 3, |chosen, candidate| {
            let mut with = chosen.to_vec();
            with.push(candidate);
            set_utility(&with) - set_utility(chosen)
        });
        let greedy = set_utility(&order);
        let mut best = 0.0f32;
        for a in 0..statistics.len() {
            for b in (a + 1)..statistics.len() {
                for c in (b + 1)..statistics.len() {
                    best = best.max(set_utility(&[a, b, c]));
                }
            }
        }
        assert!(
            greedy >= best * (1.0 - 1.0 / std::f32::consts::E) - 1e-4,
            "greedy {greedy} vs optimal {best}"
        );
    }

    #[test]
    fn greedy_placement_beats_a_single_manual_detector_on_time_to_five_sigma() {
        let flux = generate_default();
        let scene = scene_2d();
        let baseline = uniform(2.65);
        let hypotheses: Vec<VoidHypothesis> = [[-1.0, 0.0], [0.0, 0.0], [1.0, 0.0]]
            .into_iter()
            .map(|centre| VoidHypothesis {
                density: with_void(uniform(2.65), centre),
                prior_weight: 1.0 / 3.0,
            })
            .collect();
        let design = DesignScene {
            scene: &scene,
            baseline,
            hypotheses,
            flux: &flux,
            fidelity: Fidelity::L1,
            exposure_s: 3600.0,
            params: ForwardParams::default(),
            // κ sets where extra exposure stops mattering. At 1.0 every
            // candidate saturates f(TS) and the marginal gains round to zero,
            // which measures float precision rather than the design.
            kappa: 1.0e5,
            rule: UtilityRule::Expected,
        };
        let poses = candidates();
        let plan = design.plan(&poses, 2);
        assert_eq!(plan.picks.len(), 2);
        assert!(plan.gains[0] > 0.0 && plan.gains[1] > 0.0);

        // The manual choice: one detector at the first candidate.
        let manual = std::slice::from_ref(&poses[0]);
        let manual_statistics = design.statistics(manual);
        let manual_plan = DesignPlan {
            picks: vec![0],
            gains: vec![0.0],
            utility: utility(&[1.0 / 3.0; 3], &manual_statistics[0], design.kappa),
            z_squared: manual_statistics[0].clone(),
        };
        assert!(
            plan.utility > manual_plan.utility,
            "greedy {} vs manual {}",
            plan.utility,
            manual_plan.utility
        );
        let greedy_t5 = plan
            .time_to_five_sigma(0, design.exposure_s)
            .expect("signal");
        let manual_t5 = manual_plan
            .time_to_five_sigma(0, design.exposure_s)
            .expect("signal");
        assert!(
            greedy_t5 < manual_t5,
            "greedy {greedy_t5} s vs manual {manual_t5} s"
        );
    }

    #[test]
    #[ignore = "timing: run with --release --ignored"]
    fn five_hundred_candidates_stay_under_three_seconds() {
        let flux = generate_default();
        let scene = scene_2d();
        let hypotheses: Vec<VoidHypothesis> = [-2.0f32, 0.0, 2.0]
            .into_iter()
            .map(|x| VoidHypothesis {
                density: with_void(uniform(2.65), [x, 0.0]),
                prior_weight: 1.0 / 3.0,
            })
            .collect();
        let design = DesignScene {
            scene: &scene,
            baseline: uniform(2.65),
            hypotheses,
            flux: &flux,
            fidelity: Fidelity::L1,
            exposure_s: 3600.0,
            params: ForwardParams::default(),
            kappa: 1.0,
            rule: UtilityRule::Expected,
        };
        let poses: Vec<CandidatePose> = (0..25)
            .flat_map(|row| {
                (0..20)
                    .map(move |col| candidate(-3.75 + 0.4 * col as f32, -4.5 + 0.05 * row as f32))
            })
            .collect();
        assert_eq!(poses.len(), 500);
        let started = std::time::Instant::now();
        let plan = design.plan(&poses, 4);
        let elapsed = started.elapsed().as_secs_f64();
        assert_eq!(plan.picks.len(), 4);
        assert!(
            elapsed < 3.0,
            "500 candidates took {elapsed:.3} s (budget 3 s)"
        );
    }
}
