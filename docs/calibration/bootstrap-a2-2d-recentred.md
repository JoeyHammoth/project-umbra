# Parametric bootstrap — a2 on `default-slab`

Counts are re-drawn from the fitted `λ̂` and the same solver refits each replicate. The spread of those refits is the empirical σ map; the Laplace map is the local Gaussian answer the cards already show. Where the two disagree is where the approximation is not enough.

| | |
|---|---|
| Scene | `default-slab` (Default slab with a known corridor void) |
| Engine | a2 (Poisson MAP with Huber TV) |
| Prior curvature | majoriser (β/ε on every edge (the card's bars)) |
| Datasets | 30 |
| Replicates each | 200 |
| Seed | `0x7` |
| Cost | 8.9 ms/replicate, 53.6 s total |
| Observable voxels | 641 of 1024 |
| Fisher solve | 0 unresolved, worst residual 9.99e-7 |

## Coverage at the stated rate

Nominal 68.27%: the fraction of voxels with `|ρ̂ − ρ_true| ≤ σ̂`. Voxels inside one dataset are correlated by the operator, so the Wilson interval is a voxel-count interval and not an independent-sample one — the honest summary is the rate, with the interval read as an indication of how far the count could sit from it.

| | |
|---|---|
| Observed | 0.075 |
| Wilson 95% | [0.072, 0.078] |
| Contains 0.6827 | no |
| Voxels with no usable σ | 302 |
| Voxels with spread below 1e-6 | 1 |

## The estimate's bias against its spread

Coverage against the truth measures two things at once: whether the bars are the right width, and whether the estimate sits on the truth at all. This row separates them by asking how often the mean refit lies within one σ of the estimate — `|ρ̂ − mean| ≤ σ̂`, not an interval around the mean. A low value with a low rate above says the *estimate* is biased away from its own refits; a low rate above with a high value here says the spread itself is too narrow.

| | |
|---|---|
| Refit mean within one σ of the estimate | 0.554 |
| Mean absolute bias | 0.0194 g cm⁻³ |

### The same width on the refit mean

Moving the identical ±σ width onto the refit mean takes the pipeline's bias out of the centre and leaves only its width. Read together with the table above, this splits the miss into its two halves: a rate near 0.6827 here with a low rate there says the bars are the right size and the estimate's offset is the whole story; a low rate here as well says the width is wrong too, and no re-centring can repair it.

| | |
|---|---|
| Observed | 0.076 |
| Wilson 95% | [0.073, 0.079] |
| Contains 0.6827 | no |
| Voxels with no usable σ | 302 |

## The percentile interval

The ±σ table above assumes the refits are Gaussian about their mean. The 16th and 84th percentiles make no such assumption: they are the bootstrap's own 68.27% interval, asymmetric wherever the refit distribution is, and centred on the median rather than on the estimate — so they carry the bias the symmetric bars cannot.

| | |
|---|---|
| Observed | 0.040 |
| Wilson 95% | [0.038, 0.043] |
| Contains 0.6827 | no |
| Voxels with no usable interval | 914 |

## Bootstrap σ against the Fisher bars

Median ratio of bootstrap σ to Fisher σ over every covered voxel: **2.88×**. A ratio below 1 means the Laplace bars are wider than the refits actually move, which is what a prior does where the data are weak; above 1 means they are too narrow.

## What a decision would need

A ±2% decision on the mean spread needs 2500 replicates per dataset (`1/0.02²`). At 8.9 ms each that is 0.4 min per dataset, and this report's 200 replicates give a ±7.1% interval on the spread.

## Verdict

Coverage 0.075 with Wilson [0.072, 0.078]; nominal 0.6827 is outside the interval.

<!-- bootstrap-verdict engine=a2 datasets=30 replicates=200 coverage=0.0748 low=0.0719 high=0.0778 contains_nominal=false -->

Reproduced by `cargo run --release -p umbra-cli -- bootstrap --scene web/src/scenes/default.json --engine a2 --prior majoriser --datasets 30 --replicates 200 --seed 7 --report target/bootstrap/report.md`.
