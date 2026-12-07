# Parametric bootstrap — a2 on `default-slab`

Counts are re-drawn from the fitted `λ̂` and the same solver refits each replicate. The spread of those refits is the empirical σ map; the Laplace map is the local Gaussian answer the cards already show. Where the two disagree is where the approximation is not enough.

| | |
|---|---|
| Scene | `default-slab` (Default slab with a known corridor void) |
| Engine | a2 (Poisson MAP with Huber TV) |
| Prior curvature | majoriser (β/ε on every edge (the card's bars)) |
| Datasets | 30 |
| Replicates each | 250 |
| Seed | `0xd` |
| Cost | 41.2 ms/replicate, 311.7 s total |
| Observable voxels | 641 of 1024 |
| Fisher solve | 0 unresolved, worst residual 9.99e-7 |

## Coverage at the stated rate

Nominal 68.27%: the fraction of voxels with `|ρ̂ − ρ_true| ≤ σ̂`. Voxels inside one dataset are correlated by the operator, so the Wilson interval is a voxel-count interval and not an independent-sample one — the honest summary is the rate, with the interval read as an indication of how far the count could sit from it.

| | |
|---|---|
| Observed | 0.084 |
| Wilson 95% | [0.081, 0.087] |
| Contains 0.6827 | no |
| Voxels with no usable σ | 269 |
| Voxels with spread below 1e-6 | 1 |

## The estimate's bias against its spread

Coverage against the truth measures two things at once: whether the bars are the right width, and whether the estimate sits on the truth at all. This row separates them by asking how often the mean refit lies within one σ of the estimate — `|ρ̂ − mean| ≤ σ̂`, not an interval around the mean. A low value with a low rate above says the *estimate* is biased away from its own refits; a low rate above with a high value here says the spread itself is too narrow.

| | |
|---|---|
| Refit mean within one σ of the estimate | 0.555 |
| Mean absolute bias | 0.0193 g cm⁻³ |

### The same width on the refit mean

Moving the identical ±σ width onto the refit mean takes the pipeline's bias out of the centre and leaves only its width. Read together with the table above, this splits the miss into its two halves: a rate near 0.6827 here with a low rate there says the bars are the right size and the estimate's offset is the whole story; a low rate here as well says the width is wrong too, and no re-centring can repair it.

| | |
|---|---|
| Observed | 0.081 |
| Wilson 95% | [0.078, 0.084] |
| Contains 0.6827 | no |
| Voxels with no usable σ | 269 |

## The percentile interval

The ±σ table above assumes the refits are Gaussian about their mean. The 16th and 84th percentiles make no such assumption: they are the bootstrap's own 68.27% interval, asymmetric wherever the refit distribution is, and centred on the median rather than on the estimate — so they carry the bias the symmetric bars cannot.

| | |
|---|---|
| Observed | 0.041 |
| Wilson 95% | [0.039, 0.043] |
| Contains 0.6827 | no |
| Voxels with no usable interval | 902 |

## Bootstrap σ against the Fisher bars

Median ratio of bootstrap σ to Fisher σ over every covered voxel: **2.94×**. A ratio below 1 means the Laplace bars are wider than the refits actually move, which is what a prior does where the data are weak; above 1 means they are too narrow.

## How far the bars are from covering

The rate above is one threshold on `r = |ρ̂ − ρ_true| / σ̂`: a voxel covers when `r ≤ 1`. The rest of that distribution says *how* far from covered it is. For a Gaussian posterior of the right width the distribution of `r = |Z|` is fixed — its 16th, 50th and 84th percentiles are 0.500, 0.674 and 1.000, and 31.7% of it sits above one bar — so the measured median divided by 0.674 is the factor this σ map would have to grow by, and the spread of the same row across datasets says whether that factor is a scale error in the posterior or an accident of one draw.

| | observed | right width |
|---|---|---|
| 16th percentile | 2.41 | 0.500 |
| 50th percentile | 8.07 | 0.674 |
| 84th percentile | 23.85 | 1.000 |
| Share above one bar | 0.859 | 0.683 |

So the bars would need to be **12.0×** wider for their own 68.27% claim to hold. That is a measurement of the miss, not a proposed repair: a factor fitted on this campaign's own datasets would make the criterion circular, and #136 already measured that the width is shared by every replicate — which points at the posterior the bars come from rather than at their placement.

## What a decision would need

A ±2% decision on the mean spread needs 2500 replicates per dataset (`1/0.02²`). At 41.2 ms each that is 1.7 min per dataset, and this report's 250 replicates give a ±6.3% interval on the spread.

## Verdict

Coverage 0.084 with Wilson [0.081, 0.087]; nominal 0.6827 is outside the interval.

<!-- bootstrap-verdict engine=a2 datasets=30 replicates=250 coverage=0.0837 low=0.0806 high=0.0868 contains_nominal=false -->

The interval's *shape* is the second criterion: the three percentiles of `r` are within 10% of the half-normal's 0.500 / 0.674 / 1.000 when a σ map has the width it claims, so a map either clears that row or records by how much it misses. This one does not. The line below is what `tools/width-verdict.sh` reads.

<!-- bootstrap-width-verdict engine=a2 p16=2.41 p50=8.07 p84=23.85 factor=11.96 width_ok=false -->

Reproduced by `cargo run --release -p umbra-cli -- bootstrap --scene web/src/scenes/default.json --engine a2 --prior majoriser --datasets 30 --replicates 250 --seed 13 --report docs/calibration/bootstrap-a2-2d-ratio.md`.
