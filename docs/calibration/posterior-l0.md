# A posterior over the field — `default-slab`

The Laplace map is the curvature of the posterior at an estimate. This campaign samples the posterior instead — `umbra_stats::posterior`, Hamiltonian Monte Carlo on the same potential A2 minimises — and asks the question #108's first criterion asks: do the 16–84th percentile intervals of each voxel's marginal contain the truth at their stated rate?

| | |
|---|---|
| Scene | `default-slab` (Default slab with a known corridor void) |
| Physics | L0 (the forward model whose potential is concave per ray) |
| Penalty | Huber–TV, β = 1000, ε = 0.050 g cm⁻³, box [0, 3.98] |
| Sampler | 6000 trajectories × 12 leapfrogs, 1000 warmup, thin 3 |
| Datasets | 3 |
| Draws per voxel | 2000 |
| Seed | `0xb` |
| Cost | 122.5 s total |
| Voxels | 641 observable of 1024 |

## Does the chain mix?

Two chains started at half and three quarters of the box, so agreement is evidence about the target rather than about one starting point. Split-`R̂` is Gelman–Rubin over voxels, and the gate is the one A7's ensemble sampler uses.

| | |
|---|---|
| Median split-`R̂` | 1.000 |
| Datasets with `R̂` above 1.1 | 0 of 3 |
| Voxels with no within-chain spread | 0 |
| Mean acceptance | 0.858 |

### Is the posterior the right width?

Coverage is the criterion; this row is the diagnosis. `σ` averaged over the observable voxels against the RMS error of the sampled mean says how wide the posterior actually is: a ratio near one is a posterior of the right size (whether or not its intervals happen to cover), below one means the sampled field is narrower than the truth it was fitted to, above one that it is broader.

| | |
|---|---|
| Mean sampled σ | 0.00593 g cm⁻³ |
| RMS(mean − truth) | 0.00573 g cm⁻³ |
| Poisson NLL at the sampled mean | -4355992.1216 |
| Poisson NLL at the truth | -4355989.8202 |
| Mean optical depth of the sampled mean | 4369.10 |
| Mean optical depth of the truth | 4367.30 |
| σ / RMS | 1.034 |

### The row the criterion is stated against

Each observable voxel contributes `r = |mean − truth| / σ`. This table is the reference #108's first criterion is stated against: the bootstrap's own `r` row is asked to reproduce these three numbers, because they are what a correct posterior on this prior produces. The Gaussian column is the half-normal — what a Gaussian posterior would give — and it is recorded to say by how much this model is not one, not as a bar the sampler failed. The map these numbers describe is `umbra_stats::posterior::SampledSigma` — per-voxel σ and the 16–84th interval read off the chain — and the `sampled-width-verdict` line at the end of this report measures that map against the row below.

| | sampled posterior | Gaussian reference |
|---|---|---|
| 16th of `r` | 0.191 | 0.500 |
| 50th of `r` | 0.669 | 0.674 |
| 84th of `r` | 1.370 | 1.000 |
| Above 2 | 0.0400 | 0.0455 |

All three percentiles within 10% of the Gaussian reference's: **no**. A converged chain sitting this far from Gaussian is the measurement, not a defect: a Huber–TV prior holds most voxels in long flat runs and leaves a few nearly free, so the marginal is sharply peaked with heavy tails, its inner sixth narrows and its upper sixth widens. These three numbers are therefore the criterion's reference, and the bootstrap is asked to reproduce them.

## Coverage at the stated rate

The truth is a draw from the *same* prior — made by the same sampler with the data term removed — so this measures the posterior rather than the prior's fit to a hand-written field. Both intervals are measured on the identical datasets, and the Laplace map is evaluated at the sampled mean, which is its best case.

| | sampled posterior | Laplace at the mean |
|---|---|---|
| Coverage | 0.690 | 0.688 |
| Wilson 95% | [0.669, 0.710] | [0.667, 0.708] |
| Intervals | 1326 of 1923 | 1323 of 1923 |
| Contains 0.6827 | yes | yes |

## Verdict

Sampled coverage 0.690 with Wilson [0.669, 0.710] — 68.27% is inside it; median split-`R̂` 1.00 and 0 of 3 datasets above 1.1.

The sampled mean's Poisson NLL differs from the truth's by -2.3 nats, at mean optical depth 4369.10 against the truth's 4367.30. So the chains agree about the posterior and not merely about their starting point.


<!-- sampled-width-verdict engine=sampled ref=sampled p16=0.191 p50=0.669 p84=1.370 factor=1.00 width_ok=true -->
<!-- posterior-verdict model=l0 beta=1000 datasets=3 coverage=0.6895 low=0.6685 high=0.7098 contains_nominal=true rhat=1.000 nll_excess=-2.3 tau=4369.10 tau_truth=4367.30 fits=true mixed=true width_p16=0.191 width_p50=0.669 width_p84=1.370 width_ok=true gaussian_ok=false -->

Reproduced by `cargo run --release -p umbra-cli -- posterior --scene web/src/scenes/default.json --datasets 3 --steps 6000 --leapfrogs 12 --warmup 1000 --thin 3 --beta 1000 --seed 11 --report docs/calibration/posterior-l0.md`.
