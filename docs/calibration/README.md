# Calibration reports

This directory holds the recorded calibration runs and the machine-readable
verdict lines CI compares against. This page is the summary; each report is the
verbatim output of a run, and the `*-recorded.txt` files hold one line per
dimension or engine.

## Verdicts at a glance

| Area | Criterion | Verdict | Recorded result | Report |
|---|---|---|---|---|
| Look-elsewhere rate, 2-D plane | Global 3σ rate within ±20% of nominal | **PASS** | 426 of 300 000 toys over the model's 4.87σ threshold: rate 1.420e-3, 5% above nominal, Wilson [1.291e-3, 1.561e-3] inside the ±20% band [1.080e-3, 1.620e-3] | [`lee-2d-3e5.md`](lee-2d-3e5.md) |
| Look-elsewhere rate, 2-D plane, fresh seed | Repeat at the same size | Inside the band | 441 of 300 000: rate 1.470e-3, inside the band, 0.5σ of the pooled count from the recorded run | [`lee-2d-3e5-fresh-seed.md`](lee-2d-3e5-fresh-seed.md) |
| Look-elsewhere rate, 3-D volume (`24³`) | Global 3σ rate within ±20% of nominal | **PASS** | 1233 of 1 000 000 toys over the model's 4.81σ threshold: rate 1.233e-3, 9% below nominal, Wilson [1.166e-3, 1.304e-3] inside the band | [`lee-3d-24-1e6.md`](lee-3d-24-1e6.md) |
| SBC, A2 2-D | Rank calibration of the posterior bars | **FAIL** | 100 draws × 100 posterior draws, 641 observable voxels: pooled KS D = 0.4972, p < 1e-39, every parameter failing | [`sbc-a2-2d.md`](sbc-a2-2d.md) |
| Parametric bootstrap, A2 2-D | Interval coverage against nominal 68.27% | **FAIL** | Coverage 7.1% against nominal 68.27%; refit spread 2.79× the Fisher map | [`bootstrap-a2-2d.md`](bootstrap-a2-2d.md) |
| Field posterior, `l0` (A7 sampler) | Sampled map holds coverage and reproduces its row | **PASS gates** | 3 datasets × 2 000 draws: coverage 0.6895 [0.6685, 0.7098] holds 68.27%; split-`R̂` 1.000; sampled mean 2.3 nats better; width row 0.191 / 0.669 / 1.370 | [`posterior-l0.md`](posterior-l0.md) |

The two SBC-side failures describe the Laplace/TV bars the card uses by default;
the A7 field posterior row above is the reference those bars are measured
against. The case and the measurements are in
[`docs/ALGORITHMS.md`](../ALGORITHMS.md) (§A11).

## Machine-readable records

- [`recorded-verdict.txt`](recorded-verdict.txt) — one LEE line per search
  dimension: 2-D (`toys=300000`, `rate=1.420e-3`) and 3-D (`toys=1000000`,
  `rate=1.233e-3`).
- [`sbc-recorded.txt`](sbc-recorded.txt) — one SBC line per engine
  (`verdict=FAIL engine=a2 draws=100`).
- [`posterior-recorded.txt`](posterior-recorded.txt) — one field-posterior line
  per model (`model=l0 … width_p16=0.191 width_p50=0.669 width_p84=1.370`).

CI compares a new campaign run against the line for its own dimension, engine or
model, only when the new run is at least as large as the record. A comparable
run that moves a verdict opens an issue rather than being ignored. `tools/lee-compare.sh`,
`tools/sbc-compare.sh` and `tools/posterior-compare.sh` perform the comparison;
[`docs/DEVELOPMENT.md`](../DEVELOPMENT.md) has the commands.

## All reports

| Report | What it records |
|---|---|
| [`lee-2d.md`](lee-2d.md) | First 10⁴-toy 2-D run: criterion undecided at ±32% |
| [`lee-2d-1e4-fixed.md`](lee-2d-1e4-fixed.md) | Fresh-seed 10⁴ re-run after the Gross–Vitells normalisation fix |
| [`lee-2d-1e5.md`](lee-2d-1e5.md) | 10⁵-toy 2-D run that returned FAIL before the normalisation fix |
| [`lee-2d-1e5-fixed.md`](lee-2d-1e5-fixed.md) | 10⁵-toy 2-D run after the fix |
| [`lee-2d-3e5.md`](lee-2d-3e5.md) | 3 × 10⁵-toy 2-D campaign that decides the criterion (PASS) |
| [`lee-2d-3e5-fresh-seed.md`](lee-2d-3e5-fresh-seed.md) | Same-size 2-D repeat on an unused seed |
| [`lee-3d-40-2e4.md`](lee-3d-40-2e4.md) | 40³ volume, 20 000 toys: undecided by budget |
| [`lee-3d-24-1e6.md`](lee-3d-24-1e6.md) | 24³ volume, 10⁶ toys: decides the 3-D criterion (PASS) |
| [`sbc-a2-2d.md`](sbc-a2-2d.md) | SBC campaign for A2 on the plane (FAIL) |
| [`bootstrap-a2-2d.md`](bootstrap-a2-2d.md) | Bootstrap coverage for A2 on the plane |
| [`bootstrap-a2-2d-exact-prior.md`](bootstrap-a2-2d-exact-prior.md) | Same bootstrap with the exact Huber curvature |
| [`bootstrap-a2-2d-recentred.md`](bootstrap-a2-2d-recentred.md) | Same bootstrap re-centred on the estimate |
| [`bootstrap-a2-2d-ratio.md`](bootstrap-a2-2d-ratio.md) | Same bootstrap read through a scale ratio |
| [`posterior-l0.md`](posterior-l0.md) | Field posterior for the `l0` model: coverage, mixing and width row |
