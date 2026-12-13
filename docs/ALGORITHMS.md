# Algorithm portfolio

UMBRA's point is not one solver but a *family*, compared honestly on identical
data, with each method's failure mode visible. ★ marks the distinctive items.

| ID | Method | Crate | Status |
|---|---|---|---|
| A1 | Transmission EM family (Lange–Carson, OSTR, SPS) | `umbra-recon` | `TransmissionEm` implemented (L0), ordered subsets with a monotone guard |
| A2 | Nonlinear Poisson MAP + Huber TV, L-BFGS-B, box constraints | `umbra-recon` | `PoissonMap` implemented: projected L-BFGS over Huber TV, L0 and L1 |
| A3 | Opacity-domain inversion + Chambolle–Pock PDHG with TV | `umbra-recon` | `OpacityPdhg` implemented: safeguarded Newton per ray, delta-method weights, PDHG on `[L; ∇]` with a primal–dual gap |
| A4 ★ | Reference-anchored one-sided sparse deviation (FISTA) | `umbra-recon` | `SparseDeviation` implemented: monotone FISTA, closed-form one-sided prox, void and inclusion modes |
| A5 | Plug-and-play with a learned denoiser (ONNX) | `umbra-recon` + web worker | not started (stretch) |
| A6 ★ | Profile-likelihood scan, Asimov, Euler-characteristic LEE | `umbra-stats` | `scan` + `refine_lrt` implemented; the LEE calibration is #15 |
| A7 ★ | Parametric Bayesian void inversion: analytic chords, MCMC, nested sampling | `umbra-infer` | chords, ensemble sampler and slice-sampling nested evidence implemented |
| A8 ★ | Sequential GLR / mixture-SPRT, `t_5σ ≈ 25/r` | `umbra-stats` | `sprt` implemented: mixture LLR over the bank, Wald boundaries, stopping trace and the stopping-time forecast; the trace crosses the wasm boundary as one `Float32Array` (`SPRT`) and the page draws it |
| A9 ★ | Bayesian-optimal design, monotone-submodular greedy placement | `umbra-design` | pose oracle, greedy plan and worst-case rule; 500 candidates in 0.80 s |
| A10 ★ | Fisher sensitivity, local PSF, stochastic probing, inverse-iteration modes, coverage roses | `umbra-vis` | all five views implemented and tested; PSF < 50 ms/voxel |
| A11 | Laplace/Fisher covariance, parametric bootstrap, SBC | `umbra-stats` | Fisher σ map, bootstrap and SBC implemented; both maps cross the wasm boundary (`UNCERTAINTY` with `replicates`), and the page reports their disagreement; the recorded campaign says the bars are too narrow, and the field posterior that criterion was waiting for now exists and fails its *shape* while covering at 68.27% (see §A11) |
| A12 | Event-level muon Monte Carlo | `umbra-physics` | `event_mc` implemented: cut-flux-weighted cell choice, energy drawn from `Φ(>E)`, survival against `E_min(X)`; 10⁶ events match λ at χ² 23.1/14 (p = 0.059); 65 536 events in 93 ms |
| A13 ★ | Amortised SBI (NPE) via ONNX, validated with SBC/TARP | offline + `umbra-infer` | not started (stretch) |

## Measured the same way

The portfolio's numbers only mean something if they are commensurable, so every
solver is timed on one dataset at one level: the committed default scene at L0,
starting from the bulk density, with the wall-clock to a fixed **data fit** —
the Poisson NLL of the estimate. The fit is computed by the harness rather than
read from the solver, because A2–A4's own objectives include a prior and a larger
penalty would look like a better reconstruction.

`cargo bench -p umbra-recon --bench portfolio` prints per-step cost and
time-to-fit for each entry, and CI runs it on every push. A 10% regression gate
needs a controlled baseline and is M6's work; until then the number is recorded
in each run's log.

A3 is measured differently on purpose: it has a dual certificate, so "converged"
means the gap fell to a fraction of the objective rather than that the iterate
stopped moving. On the shared scene the gap falls from `1.9e8` to `2.3e5` in 200
iterations — but the primal objective *rises* 20 times along the way, by up to a
factor of 1.89. PDHG is not a descent method: the primal moves while the dual
catches up, and any claim that its objective decreases monotonically would be
false. What is guaranteed is the gap, which is why it is what the solver reports
and what the test asserts.

Its exit criterion is therefore stated about the best iterate rather than every
iterate (#12, re-scoped): the best objective the solver visits is at least two
orders of magnitude below its start, the final iterate stays within a factor of
ten of that best, and the gap falls and stays non-negative. The rise count is
still printed on every test run, so the non-monotonicity is a measured number in
the log rather than a claim nobody checks.

A4 is measured against A2 on both scenes, on the void's own footprint taken from
the scene geometry rather than from "wherever the truth is low" — the slabs are
2 m thick in a 16 m grid, so the naive mask measures the vacuum outside them.
The deviation never leaves `[−ρ_ref, 0]`, and the objective never rises: the
monotone safeguard in the step is what makes that a property of the algorithm
rather than a hope about the inertia. On the shared single-view scene A4 recovers
the corridor to a mean error of **0.099 g cm⁻³ against A2's 0.143**, while fitting
*slightly better* (`−4.665487e8` against `−4.665473e8`) — the one-sided bound says
the corridor cannot be denser than the rock around it, which is information a
smoothness prior does not have.

On the four-view scene the ordering reverses: A2 reaches **0.160** in the buried
capsule against A4's **0.374**. That is the honest boundary of the method. Four
views already supply the information TV was standing in for, and the `ℓ₁` weight
then only costs contrast. A4's advantage is real but specific — one view, or a
small cavity in a known structure — and a portfolio where each member wins
somewhere is more useful than one whose favourite wins everywhere. The test
asserts the first result and records the second rather than dropping the scene
that disagrees.

**A11, error bars.** The Laplace approximation needs the curvature of the
posterior at the estimate, and for this likelihood the data part is the Fisher
information `F = Lᵀ diag((∂λ/∂X)²/λ) L` — two sparse products with the operator
every solver already holds, so `F` is never assembled. Per-voxel σ is the
diagonal of `(F + C + 1/σ_level²)⁻¹`, obtained by one conjugate-gradient solve
per voxel rather than by inverting anything: at 1024² the inverse is already
4 MB, and the grid grows. The CG diagonal agrees with a dense Gauss–Jordan
inverse on a coupled four-voxel system to `1e-4` relative, and on independent
Poisson cells the intervals cover the truth at the rate they claim — the test
measures coverage over 3200 intervals and requires it inside 64–72%, with the
predicted σ within 7% of the empirical spread of the estimates.

Two choices are physics rather than numerics. **A voxel no ray responds to is
reported unconstrained**, not given a σ: on the shared 32-ray scene **383 of
1024 voxels are never traversed**, and their variance would otherwise be
whatever the prior asserted. And the prior curvature is TV's *quadratic
majoriser*, `β/ε` on every edge, not the exact Hessian — the exact Hessian is
zero across every detected edge, which leaves the precision near-singular at
exactly the features the bars are meant to describe (measured at the time: every
column hit its iteration cap, residual above `10²`; at the estimate the campaign
fits it converges instead, see below). The majoriser keeps the prior's
statement and slightly understates σ at a sharp boundary, which is stated here
because it is the one place the bars are deliberately not the exact Laplace
answer.

TV alone cannot make the problem invertible: a constant offset changes no edge
difference, so the uniform field is an exact null direction and the effective
condition number leaves f64 (a diverging CG residual, not a slow one). A level
prior of ±0.5 g cm⁻³ on the mean density constrains that one direction and
nothing else; it is a statement about the scene, so it is a configuration value.

**What the solve costs, and which levers are not it.** The map is one CG solve
per constrained voxel: on the default scene 641 columns at 118 iterations each,
**75 670 iterations**, which on the page cost **4.1 s of a 14.5 s chain** (6.3 s
on an earlier run of the same build) — the largest single stage after the sampled
chain, and the one the cold-chain profile pointed at. Three candidate levers were
built and measured natively against the scene itself (`32` rays, 1024 voxels, the
scene's own density as the estimate, repeated runs), so the numbers below are
about the kernel and not about a browser's mood.

*Batching the columns is slower.* Solving 32 columns per sweep of the operator —
the obvious way to amortise the sparse product — moves the map from **2.65 s to
4.28 s** (medians over three runs). The operator has 1 280 non-zeros, so a sweep
is not what the solve pays for; the per-column work over `x`, `r`, `p` and `Ap`
is, and batching it adds strided access to exactly those vectors. Not shipped.

*The level prior is not what CG is chasing.* Inverting the rank-one level term
exactly in the preconditioner (Sherman–Morrison over `diag(B)⁻¹`) was expected to
remove a 4-decade eigenvalue gap — `λ = 4` against `β/ε = 2 × 10⁴` — and it left
the iteration count where it was: **75 721 → 75 670**. The slow directions are
the TV modes the 32 rays barely see, not the level, and the extra pass per
iteration costs more than 51 fewer iterations save. Not shipped.

*What is left is latency, not bandwidth.* At 1024 entries a serial dot product is
a thousand dependent adds: the vector units idle waiting on the previous add, and
most of an iteration is three of those. Four independent accumulators — the same
products in a different rounding order, bounded at `10⁻⁴` by the dense-inverse
test — are faster in **5 of 6 paired rounds**: best run **2.15 s → 1.80 s**,
medians **2.32 s → 1.99 s**, same 75 670 iterations and the same σ sum to seven
digits. The remaining lever is the iteration count itself, which needs more than
a better diagonal; the next paragraph is the one that bought it.

**The iteration count was the lever, and a pyramid collects it.** The solve is
now preconditioned by a symmetric V-cycle over aggregated grids — 32 × 32 →
16 × 16 → 8 × 8, the coarsest inverted outright — in front of the same
conjugate gradients. Every level is the *exact* Galerkin product `PᵀAP` of the
level below it, with `P` piecewise-constant over 2 × 2 blocks: a ray's path
lengths are summed into the block it crosses, a prior edge inside a block
contributes nothing (a block-constant field has no difference across it) and
one between blocks keeps its weight, and the level prior scales by the block's
area. So the coarse problem is the same physics on fewer voxels rather than a
coarse approximation of it, which a test checks entry by entry against the
operator. Measured on the scene in five paired rounds (`Jacobi`, then
`Multigrid`, so the machine's drift cannot be read as their difference):
**75 675 → 9 032 iterations** — 118 → 14 per column, **8.4× fewer** — best
**1.54 s → 0.99 s**, medians **1.81 s → 1.42 s**, four of the five rounds in
the pyramid's favour, with the σ sum **3.603130**, the 383 unconstrained voxels
and the worst residual `1.0e-6` identical. In the wasm build the same task cost
**1.35 s** where the cold-chain profile below recorded 4.1–6.3 s.

The wall clock gains less than the iteration count because a V-cycle is not one
apply: at 1024 voxels a sweep, a restriction and three levels' bookkeeping are
all small enough that overhead is a real fraction of the arithmetic, and a
preconditioned iteration cost about eight of the diagonal's. That ratio is also
why the pyramid is bounded (six levels, and no more than 65 536 voxels) rather
than applied everywhere: each level holds its own copy of `L`, and a system
large enough for that copy to matter is one where the memory is worth more than
the iterations. Two sweeps per side were measured too — 8 160 iterations — in a
different window, where the paired ratios (0.64–0.92) overlap the single-sweep
run's (0.50–1.20), so the machine could not separate them; one sweep per side
is what ships, because it does fewer applies per iteration for 11% more
iterations. A grid with an odd axis, one below the coarsest level, or one whose
coarsest precision is singular keeps the diagonal and behaves exactly as it did
before the pyramid existed.

**The pyramid in three dimensions.** The rows above are the page's slice — 1 024
voxels, 32 rays. A11 is also asked about campaign volumes, so the same kernel was
run on the campaign scene's geometry at 8³, 16³, 24³ and 40³ (`target/sigma-bench`,
gitignored; native release, `-C target-cpu=native`, one ray per column at the
page's 0.5 m pitch and the scene's own β/ε). Iterations per column fall from
**41 to 10** at 8³, **76 to 14** at 16³, **115 to 19** at 24³ and **194 to 20** at
40³ — 4.1–9.5× fewer, against 8.4× on the page — with the σ sums identical to
seven digits in every pair. The wall clock is what moves with the volume: the
pyramid's iteration count barely follows the grid (10 → 14 → 19 → 20 per column)
while the diagonal's grows with it (41 → 76 → 115 → 194), so the ratio a
five-applies-per-iteration cycle can spend widens as the volume grows. Measured
per column, the pyramid is **1.5× slower at 8³** (medians 0.24 → 0.36 s over
three paired rounds), **a wash at 16³** (5.11 → 4.90 s, paired ratios 0.93–1.14),
**1.25× faster at 24³** and **2.3× faster at 40³**
(257 → 110 ms per constrained column, one round). The 24³ row is the whole map:
**13 824 columns, 515.0 s Jacobi against 412.8 s multigrid**, 114 → 19 iterations
per column, σ sum 52.120499 either way — run separately rather than paired, so
the ratio carries the machine's drift. So the pyramid's case is a volume case:
1.3–1.5× on the page's 32², the same at the campaign's 24³, more as the volume
grows.

The 40³ row is measured per column, not per map. Each of its solves is the full
64 000-voxel precision, but only 16 of the scene's 1 600 rays are kept, which
constrains 640 columns and thins the data term every iteration applies — so the
ratio is a direction rather than a precise speed-up. At the rate those columns
paid, the whole map is **7 056 s (2.0 h) with the pyramid against 16 463 s (4.6 h)
without**: a projection, because a serial map of that size is not something a
session runs, and the 24³ map is the largest measured whole. None of this changes
what ships: the page is 2-D, where the pyramid already pays, and the fallback
still covers every grid that cannot coarsen.

**What the campaign found.** The bars above are now measured rather than
asserted. `umbra sbc` (100 draws × 100 posterior draws, seed 7, 641 observable
voxels) puts the pooled rank histogram at KS `D = 0.4972`, `p < 1e-39`, with
every rank in the two end bins and all 641 parameters failing individually: the
posterior drawn from the Laplace marginals is far narrower than the truth, which
is the over-confidence signature. The parametric bootstrap says the same from the
other side (`docs/calibration/bootstrap-a2-2d.md`, 40 datasets × 60 replicates):
`|ρ̂ − ρ_true| ≤ σ̂` holds for **7.1%** of voxels against the nominal 68.27%
(Wilson 95% [6.8, 7.4]%), and the refits' own spread is **2.79×** the Fisher map.
Two independent instruments, one conclusion. Part of the gap is the TV prior's
bias, which no σ about the estimate can cover, and part is `β/ε = 2 × 10⁴` pinning
neighbouring voxels to about 0.005 g cm⁻³; the campaign records the size of the
defect and leaves the fix — a posterior that is not a quadratic majoriser — to
A7's sampler, which the same harness will then check.

**The curvature is not the lever.** The paragraph above blames the majoriser, so
that was measured rather than assumed. `--prior exact` builds the same graph —
one walk over the grid, so the two maps cannot disagree about the stencil — with
`β/ε` only where the fitted difference is inside the Huber band, and the campaign
reports both. At the same seed and size the exact curvature converges (0 columns
unresolved, worst residual `1.0e-6`) and gives a Fisher map 1.33× wider, so the
refits' spread is **2.09×** the Fisher map instead of 2.79× — and coverage stays
at **7.1%**: not one voxel moves from outside the interval to inside it.
Asking instead how often the mean refit lies within one σ of the estimate —
`|ρ̂ − mean| ≤ σ̂`, which is a bias-against-width question, not interval coverage —
puts **51%** of voxels inside, with a mean absolute bias of 0.021 g cm⁻³. So the miss is roughly half bars that are ~1.3×
too narrow and half bias that no interval about the estimate can cover, and
neither is reachable by a better curvature. Both halves are separate numbers in
the report now (`docs/calibration/bootstrap-a2-2d-exact-prior.md`), so the fix
can be checked against them instead of against their sum.

**The percentile interval is worse, and the zero widths are the solver's.** A
16–84th percentile interval is the bootstrap's own interval rather than a
Gaussian `±σ`: it is asymmetric where the refits are, and centred on their median,
so it carries bias the symmetric bars cannot. Measured, it covers **4.1%**
[3.9, 4.3]% of voxels against the `±σ` map's 7.1% — because its width still
scales with a spread that is too small, and moving an interval's centre cannot
repair a bias larger than its half-width. The 514 voxels with no usable `σ` are
not arithmetic either: the variance is now two-pass (the one-pass `E[x²] − E[x]²`
form rounded a real `1e-7` spread to zero), and only **3** voxels have a spread
between zero and `1e-6`; the rest return the identical field on every replicate.
The solver pins them, a bootstrap cannot measure a spread its pipeline does not
produce, and the count is reported rather than hidden in a rate.

**Re-centring does not rescue it, and that is now measured.** If the miss were an
offset an interval could be moved onto, putting the same `±σ` width on the refit
*mean* would cover. It does not: 30 datasets × 200 replicates
([`docs/calibration/bootstrap-a2-2d-recentred.md`](calibration/bootstrap-a2-2d-recentred.md),
8.9 ms/refit, 53.6 s) give **7.6%** [7.3, 7.9] for the re-centred bars against
**7.5%** [7.2, 7.8] for the bars about the estimate. The refits inherit the
estimate's offset — the prior shrinks every replicate the same way — so the bias
is invisible to a bootstrap of the same pipeline, and no interval arithmetic can
repair it. That settles which half to attack: the posterior, which is A7's
sampler's job and the harness's next subject.

**How far the bars are, not only whether they cover.** A coverage rate is one
threshold on `r = |ρ̂ − ρ_true| / σ̂`, so it cannot say whether the map is 10% or
ten times too narrow. The campaign now records the whole ratio
([`docs/calibration/bootstrap-a2-2d-ratio.md`](calibration/bootstrap-a2-2d-ratio.md),
30 datasets × 250 replicates, seed 13, 641 observable voxels, 14.9 ms/replicate on
the recording machine, 112.2 s; the re-run that added the width verdict below took
22.6 ms/replicate and 171.0 s on the machine that last regenerated it, with every
percentile identical
because the seed fixes each draw): coverage **8.4%** [8.1, 8.7], and the ratio's
16th/50th/84th percentiles
are **2.41 / 8.07 / 23.85**. A Gaussian posterior of the right width would put
those at 0.500 / 0.674 / 1.000, because that is the distribution of `|Z|`, so the
bars would have to be **12.0×** wider for their own claim to hold. The fresh seed
and the 30 × 250 size settle the question the earlier runs left open — the
interval is nowhere near 0.6827, and this is not a fluctuation.

The shape matters more than the factor. The observed `p16/p50` is 0.30 where the
half-normal's is 0.74: the errors are far more tail-heavy than a Gaussian, so a
single 12× stretch would buy the rate at the median while leaving the inner
sixth too wide and the upper eighth too narrow. Neither a fitted scale nor a
shift is a repair — #136 already measured that every replicate shares the miss —
which is why the campaign stops at recording the factor rather than applying it.
What would move the number is a posterior that is not a local Gaussian statement
about the likelihood. A7's ensemble sampler is not that instrument: it samples
nine void parameters (`umbra_infer::sampler::Problem`), not a 641-voxel field, so
it cannot refit a voxel map and the campaign's `--engine a7` still refuses rather
than running A2 under another name.

**The criterion, restated as the object that exists.** A rate is one threshold on
`r`, and #108's first criterion was written as a rate. The measurements above say
something stronger than "the number is wrong": nothing in this tree samples the
field, so no run of this campaign — at any size, with either curvature, with
either interval — could move the rate onto 68.27% except by accident. A criterion
that only a missing object can meet cannot be worked on, so it is restated as the
shape of the same distribution: the 16th/50th/84th percentiles of `r` must sit
within 10% of the row a correct posterior on this model produces. At the time
that row was unavailable and the half-normal's **0.500 / 0.674 / 1.000** stood in
for it, being the shape a Gaussian posterior has by construction. The sampler then
measured the row this model actually has (**0.191 / 0.669 / 1.370**, next
paragraph), and that row is what the criterion is now stated against; the
half-normal stays in the report as the Gaussian reference beside it, because the
distance between the two rows is itself the finding. The test is a harder one
than a single threshold — a rate can be passed by luck and three percentiles
cannot — and the Laplace map misses the sampled row by **12.6×, 12.1× and 17.4×**
at 2.41 / 8.07 / 23.85, which the report records as the size of the miss rather
than as a correction to apply. Both verdicts are machine lines read by the gate
(`bootstrap-width-verdict` by `tools/width-verdict.sh`, `posterior-verdict` by
`tools/posterior-verdict.sh` the way `sbc-verdict` is read), so neither recorded
row can rot silently. #108 stays open on the bootstrap's row: what the
restatement buys is a bar that names the object a replacement posterior has to
be, instead of a bar that only a different kind of measurement could reach.

**The object now exists, and it says the reference is the wrong one.**
`umbra_stats::posterior` samples the field itself — Hamiltonian Monte Carlo on
exactly the potential A2 minimises, `β TV_ε(ρ) − Σ (y ln λ − λ)` over L0, with a
dual-averaged step size — and is validated before it is trusted: against a
brute-force posterior for one voxel and for two coupled ones, against a finite
difference of its own gradient at every site including the Huber kink, and
against the closed-form quartiles of the box with no data and no penalty. `umbra
posterior` runs it on the campaign's scene
([`docs/calibration/posterior-l0.md`](calibration/posterior-l0.md), 3 datasets ×
2 000 draws per voxel, tens of seconds a chain).

On the seven points of that report: coverage **69.0%** [66.9, 70.1] with 68.27%
inside it, split-`R̂` **1.000**, acceptance 0.86, and a sampled mean whose Poisson
NLL is **2.3 nats better** than the truth's — so this is the posterior and not a
corner of it. The Laplace map evaluated at that same mean covers **68.8%**, which
is the first evidence here that the local approximation is good on this scene and
that the recorded failure is the *bootstrap pipeline*, not the curvature.

The criterion's own row then fails on the exact posterior: the 16th/50th/84th
percentiles of `r` are **0.191 / 0.669 / 1.370** against the half-normal's 0.500 /
0.674 / 1.000. The median matches to 1%, the inner sixth is 2.6× too narrow and
the upper sixth 1.4× too wide. That is not the sampler's error to fix: a Huber–TV
prior holds most voxels in long flat runs and leaves a few nearly free, so the
marginal is sharply peaked with heavy tails and `r` inherits them. The half-normal
is a Gaussian posterior's shape, this model does not have one, and so #108's first
criterion as originally written could not be met by any correct method on it —
the bootstrap's 12× was measured against a reference the model lacks. What the
sampler buys is the row the criterion is now stated against: **0.191 / 0.669 /
1.370**, computed from the exact posterior rather than from an estimate. The
bootstrap misses that row by 12.6×, 12.1× and 17.4× at 2.41 / 8.07 / 23.85, so the
criterion is now about a reference that exists and a σ map that can be asked to
reproduce it.

The map itself is now that object. `umbra_stats::posterior::SampledSigma` reads
per-voxel σ and the 16–84th interval off a chain, and the posterior campaign
computes its coverage and its `r` row *through* that map rather than through two
ad-hoc arrays, so the thing a caller gets and the thing the criterion measures
are the same. The report's `sampled-width-verdict` line reads
**0.191 / 0.669 / 1.370, factor 1.00, `width_ok=true`**, and the recorded row is
a constant in the campaign rather than that run's own numbers — so the check is
that a fresh sample reproduces the row, not that a number equals itself. The
first CI run of that job is the evidence the tolerance is sized right: on
Linux, where a different `libm` sends the leapfrog down different accept/reject
paths, the draws differ from the recorded ones and the row reads
**0.210 / 0.652 / 1.395** with coverage **0.684 [0.663, 0.704]** — still inside
the 10% band and still covering 68.27%. The seed makes a run reproducible on one
machine; the band is what makes it comparable across machines. That
closes #108's criterion 1 on the sampled marginal. The refit bootstrap stays in
the tree and in its report as the estimator that misses the row by 12.6×, 12.1×
and 17.4×; what changed is which map the criterion is satisfied by, not the
measurement that the other one fails.

Two things had to be right before that could be read at all, and both are now
measured rather than assumed. Convergence: at 400 trajectories the same campaign
reports `R̂` 0.999 with a mean fitting **5 900 nats** worse than the truth — two
chains that share a start, a metric and a valley agree with each other and not
with the data — so the verdict gates on that fit as well as on `R̂`, and 2 000
trajectories still miss it (4 700 nats). The scene: its mean optical depth is
**4 369**, so `exp(−τ)` is zero in every float the pipeline carries and most rays
are opaque and carry no gradient; only rays whose ρ has not yet saturated
constrain anything. The campaign reports the depth beside the fit for that reason.

**What the card ships: Laplace by default, the sampled marginal on request.** The
default is still the Laplace map, because it is instant and the row that says how
far from the sampled answer it sits is printed beside it: coverage **69.0%
[66.9, 70.1]** and `r` at **0.191 / 0.669 / 1.370**, with
`docs/calibration/posterior-l0.md` cited in the caption. What changed is that the
calibrated map is now reachable from the card rather than only from a bench: the
button says what it costs, and pressing it runs one chain as a `POSTERIOR` task,
transfers σ and its 16–84th interval as three `Float32Array`s, and draws the bars
from that map. Measured in the wasm build: **11.5 s** for this scene's 1 024
voxels at the campaign's 6 000-trajectory budget, which is the "about 12 s" on
the button; the caption then reports the wait *this* machine paid, because the
worker times the round trip (`wasm32` has no clock, so the boundary cannot).

The budget is the campaign's rather than a cheaper one, and that is the measured
part: at 400 trajectories `R̂` reads 1.000 while the sampled mean fits **5 900
nats worse** than the truth, and 2 000 still miss it by 4 700 — two chains that
share a start, a metric and a valley agree with each other and not with the data.
A shorter chain is therefore a confidently wrong answer at a lower price, which
is why the default is a labelled approximation and the exact answer is opt-in
instead of silently slow. The browser check clicks the button and requires the
sampled span to arrive with 2 000 draws and a measured wait, so neither the task
nor the caption can regress unnoticed.

The chain is kept per counts key for the session. The page's pipeline re-runs on
every exposure change, so without that store a reader who moved the slider away
and back would pay seconds for a picture that was already on screen — the same
counts under the same content key. Measured on the built page by a probe that
timestamps every worker post: sampling 3 600 s costs **10.7 s**, moving to 4 200 s
costs **17.0 s** (its own chain, **8.7 s**, on counts the store had never seen),
and returning to 3 600 s costs **2.5 s** with the map kept and the original
10.7 s figure still quoted. What is kept is the map and the wait it cost, not a
re-measured one, and the caption says when it was reused; the browser check
changes the toy count after sampling and requires the map to come back marked as
reused rather than re-run.

**The byte cap, and the one budget no scene approached.** The measured
two-exposure set is 19 results and **0.7 MiB**, the largest a 0.54 MiB result,
against a 64 MiB cap — a cap that could only ever fire on a bug rather than on a
scene this page can build, and so a guard that had never been tested by anything.
It is now **8 MiB**: still 340 KiB per entry at 24 entries, about nine times the
measured average, while a scene four times this one's voxel count would fit. A
test writes 24 × 400 KiB results so the *cap*, not the entry count, has to
evict, which is what keeps the guard from drifting back to decorative.

**Where a return trip went, and why it is now a cache hit.** A probe that
timestamps every worker post and every IndexedDB call (the built page, this
machine) split a 4 200 → 3 600 return of **8.1 s** into **5.9 s of worker time**,
**1.0 s of cache eviction**, **0.7 s of cache writes**, and the balance in the
commit and the repaint; inside the worker time `UNCERTAINTY` was **4.6 s** and all
ten tasks were cache *misses*. The store kept 16 entries while two exposures need
19 — `BUILD_SYSTEM` and `EXPECTED` are shared, so the second exposure adds ten
results and the sampled map a further one — and eviction is oldest-first, so a
return trip re-ran one `UNCERTAINTY` fit (a conjugate-gradient solve per voxel)
rather than the 10 s chain.

The budget is now **24**: two exposures' pipelines and the sampled map, with room
for a third partial one. The same return then costs **2.5 s** — ten hits, 0.2 s
of worker time and no eviction at all — and the return after that **2.3 s**. What
is left is ten structured-clone reads and the canvases.

The eviction pass no longer reads the payload store either. Age and size live in
a separate `meta` store written in the same transaction as the result, so a trim
scans a few dozen bytes per entry instead of deserialising every cached typed
array on the thread that is painting. At the old 16-entry budget that cut the
scans of the 8.1 s return from **990 ms to 362 ms** across ten writes, and those
of the first 4 200 s move from **595 ms to 161 ms**; with the wider budget a
two-exposure visit has nothing to trim, so what remains is the clones.

**Where the remaining 2.3 s is.** The same probe now also separates its own
settle period from the page's work and sums the ten cache reads. A fully-hit
return costs **2.3 s on the wall**, of which **0.8 s is the probe's 500 ms quiet
period plus its 200 ms settle** — not the page — leaving **1.5 s of page time**:
**0.2 s of worker time, 1.1 s inside ten IndexedDB reads** (about 0.1 s each;
the largest, a 0.54 MiB result, at 0.25 s) **and 0.3 s of React commit and canvas
paint**. The next return was **2.0 s** (page 1.2 s: 0.9 s reads, 0.2 s commit).
The hit path was therefore the serialised structured-clone reads rather than the
renderer: one asynchronous request per result, ten times, each copying a typed
array through the clone algorithm.

**The store is now read whole, once.** Ten sequential `get` requests cost about
**0.1 s each** — even the 0.05 s `BUILD_SYSTEM` record — so the price was the
transaction and the scheduling rather than the copy, and no scene change would
have paid less. `IdbCache` reads the payload store with one `getAll` and one
`getAllKeys` in a single transaction the first time a chain asks for anything,
keeps the records keyed in memory, and adds later writes to that map as they
commit; a return then asks a `Map`. Measured on the same probe and this machine,
a fully-hit return is **0.2–0.3 s of page time** (wall 0.9–1.0 s, of which
0.7–0.8 s is the probe's own settle), with one `getAll` of 14 records in the
whole run and **no per-key request at all**: five times faster than the 1.5 s it
replaced, and as fast as the four canvases it commits take to paint. Eviction
deletes from the map as well as from the store, so the memory the byte budget
bounds does not grow with the session.

The browser check now gates the path. It moves the exposure 600 s away and back
and requires the return in under 6 s. That is not a frame budget — a shared
runner is not a controlled machine — it separates a hit from a re-run of the
ten-task pipeline, which on this scene differ by a factor of five or more; the
run that shipped this returned in **0.4 s**.

**A reload became the same hit.** The store has always survived a reload, but
the first chain after one recomputed all ten tasks: an operator, its λ and the
counts are worker state, and a cached result is only data. The page now rebuilds
exactly those three — `BUILD_SYSTEM`, `EXPECTED`, `SIMULATE` — and answers the
seven expensive stages from the store. A warm reload of the built page
assembles in **1.0 s**, with only those three reaching a worker, against
**15.1 s** for the same page with an empty store; the browser check reloads the
page the offline step left behind and fails above 6 s.

**A build is an input too.** A deploy that changes a solver leaves every
payload identical, so without a version in the key a reload after one would be
answered with the previous build's fit — the stale hit ADR 0003 calls worse
than a miss. `vite.config.ts` injects the commit as `__CACHE_BUILD__`
(`GITHUB_SHA`, else `git rev-parse`), every content key hashes it, and a new
build therefore starts from an empty cache. The cost of being wrong is one
chain; the cost of the alternative is a page publishing a number its shipped
code did not compute.

**Where a cold chain goes, and why the σ map is all of it.** Two runs of the
same probe put a cold 4 200 s chain at **14.5–15.5 s of page time**:
`UNCERTAINTY` **4.1–6.3 s**, `POSTERIOR` **8.2–8.8 s** — the sampled map had been
asked for on the counts before — and every other stage together **0.6–0.8 s**
(`MCMC` 0.42, `LEE_CALIB` 0.12–0.16, `SPRT` 0.03–0.05,
`BUILD_SYSTEM`/`EXPECTED`/`RECON` at most 0.03 each; `EVENT_MC` is keyed by
scene and seed, so it was a hit). Without the sampled map the chain is
**4.7–7.1 s**, of which the σ map is **87–89%**: one conjugate-gradient solve
per voxel for the diagonal of a 1024 × 1024 precision, Jacobi-preconditioned and
capped at 400 iterations. The lever was that kernel, and not scheduling: every
other stage is already at or below a tenth of a second, and the tasks after
`RECON` cannot be spread across workers while the operator, λ and counts a
cached key depends on live in only one of them. The kernel has since changed
(§A11's pyramid): the same task now costs **1.35 s** on the page against the
4.1–6.3 s this profile measured. Re-measured on the merged build (six runs of the
same probe, 2026-12-14), the cold chain is **4.0–7.0 s** from navigation to
`Assembled` and `UNCERTAINTY` is **1.7–3.5 s** of it — **31–51%**, not 87–89%.
The rest is the two `EXPECTED` tasks the Observatory asks for (0.5–1.2 s each, on
other workers, so they overlap), `MCMC` at 0.35–0.6 s, `LEE_CALIB` 0.13–0.33 s,
`BUILD_SYSTEM` 0.3–0.5 s, and every remaining stage at or below 0.07 s. The σ map
is still the largest single worker, but it is no longer the chain: it is half of
it, with a second of everything else and a second of boot beside it.

**The page does not wait for the chain to draw.** The committed state is one
consistent universe — density, scan, bars, ellipse, toys — and it can only exist
after the last stage, so the density used to arrive with everything else. It does
not have to: `RECON` is the fourth of ten stages, and on a cold load the field is
finished while the σ solve, the scan and the sampler still run. Measured on the
same probe: **density painted at 2.2 s, chain assembled at 12.3 s**. Only the
field crosses over — the scan, the bars and the ellipse in the committed state
describe the *previous* reconstruction, and drawing them beside a new one would
pair a picture with a measurement of other data — so the preview carries the
field and its grid, the caption says the rest is still running, and the
committed state replaces all of it. The two times above are the cold-load probe's
(`Page.navigate` to the canvas' first `width` attribute, and to the status line
reading `Assembled`), and the browser check pins the *order* rather than the
times: every 100 ms it reads the status line and the canvas together, and it
fails if the canvas has no width or no lit pixel before the status stops saying
`Assembling`. That is the property a faster machine cannot change, so it is the
one worth gating. The gate can fail: with the preview disabled the check reports
"the density canvas was never painted while the chain was still running", which
is the page this change replaced.

**Boot is a tenth of the first visit, and the payload is already gated.** The
cold load was then split into what happens before any compute and what is
compute. Same run as the row above: the document is done at **79 ms**, the
landing route's entry chunk at **255 ms** (88 kB transferred, 279 kB raw), the
first task is posted to a worker at **902 ms**, and its reply — `BUILD_SYSTEM` —
lands at **1 286 ms**, **384 ms** of which is inside the worker. Nine resources,
91 kB transferred. So the whole of boot is **1.3 s of a 12.3 s visit**: the chain
is the other 11 s, and the module is not where a first visit's time goes. The
647 ms between the chunk and the first post is the worker pool, the IndexedDB
open and React's first effect — the part neither payload budget (§1.5's landing
JS ≤ 250 KiB, §7.7's wasm ≤ 700 KiB gzip, both gated by `check:budget`) nor the
browser check's pinned values can see. The wasm module's own fetch is not on the
page's resource timeline at all, because `wasm-bindgen` loads it inside the
worker, so its share is inside that 384 ms together with the instantiation and
the operator build; splitting those would need timing inside the worker's own
script. The chain's total moves with the machine (15.1 s on an earlier run of the
same build); the 1.3 s of boot is the part that did not.

**That gap, split into the three things that can be in it.** Patched before the
page's own scripts run, the probe now marks the moment the status element first
exists (React's first commit), the moment the first content key's SHA-256 starts,
the moment a `Worker` is constructed, and the moment of the first `postMessage`.
A later run of the same probe — after the pyramid and the early paint, so its
chain is shorter — put the chunk at **145 ms** and the first post at **617 ms**:
of the **472 ms**, **196 ms is React's first commit**, **256 ms is the first paint
and the effect that runs after it** (it ends where the content key starts),
**19 ms is the worker thread** and **1 ms is the post**. The pool is not the gap,
and neither is storage: the cache's first `open` lands at **883 ms**, after
`BUILD_SYSTEM` has already replied, because the first chain after a load is
`fresh` and never looks a key up. So the gap is the page drawing itself once, and
the only lever there is a smaller first render — a design change, not a fetch
that can be deferred. This run's whole of boot is 617 ms and its chain 4.9 s, on
the same build whose earlier cold load was 12.3 s: the split is the part that
holds, the totals are the machine's.

**What those two phases spend, now that they are sampled.** The probe can also
run a V8 CPU profile across the boot (`UMBRA_CPU_PROFILE=1`, 0.1 ms sampler), and
it records long tasks and paint entries beside it. Two runs of the merged build
put the chunk at **187–256 ms**, the commit **181–251 ms** after it, the content
key **260–409 ms** after that, and the spawn and post together **2–33 ms**. Inside
the commit window the profile attributes **118 of 183 ms to JavaScript from the
app bundle** — the render and the DOM insertions — plus 28 ms to `(program)`;
the long-task observer sees exactly two tasks there, **70 ms and 101 ms**, which
is the module work and the render-and-commit. The window after it is not React at
all: **325 of 354 ms is `(program)`**, with about 20 ms of named functions, and
`first-contentful-paint` lands at **648 ms, 8 ms after the content key starts**.
So the gap is one paint of one page, not an effect doing arithmetic: React's
commit is cheap, and what follows it is the browser styling, laying out and
rasterising 153 elements and 4 canvases (the DOM the first commit actually
produces). That is also why "a smaller first render" has a narrow meaning here:
there is no large component tree to memoise, so the only levers left are fewer
canvases or less style before the first paint — a design change, and one whose
price the software rasteriser used by the headless check exaggerates. On a
GPU-composited browser the same paint is a fraction of 250 ms, which is why the
check gates the order of the early paint rather than any of these times.

One 6.8 s return in the same run put **4.7 s in the `EVENT_MC` read alone** while
the other returns read the same record in 0.19–0.25 s. That is a main-thread
stall — garbage collection or the software rasteriser — rather than a property
of the entry, and it is why the phase totals above are quoted as a range rather
than to 0.1 s.

**Verdict on the refit bootstrap: it stays, as the recorded negative result.** The
question this issue kept open was whether the estimator should be deleted once
the sampled map became the answer. It should not: its report is the measurement
that *resampling the data cannot see the bias*, and deleting it would delete the
evidence for that claim. `docs/calibration/bootstrap-a2-2d-ratio.md` records what
it is worth — `r` at 2.41 / 8.07 / 23.85 against the sampled row, coverage 8.4%
against 68.27%, 514 voxels pinned by the solver so it returns an identical field
on every replicate. It is never the card's calibration: the card's opt-in "Refit
16 Poisson draws" exists to *show* the disagreement with the Laplace map, and the
numbers it prints are labelled as a measurement. So it stays in the tree, in
`umbra bootstrap`, and in a module doc that says what it is not.

The result card is `umbra_recon::ResultCard`, which also reports when its bars
did not converge, so a UI can show the estimate without inventing an interval.

The scene has one detector, so its 32 rays are a single view. That is enough to
compare solvers and not enough to test ordered-subset acceleration, which needs
several distinct views to alternate between — the criterion in #10 is re-scoped
to a multi-view scene for exactly that reason. That scene now exists:
`web/src/scenes/multiview.json`, four poses, 64 rays, with a void buried at the
mid-plane that no single view can place.

Measured on it, A1 reaches 90% of a full sweep's objective decrease in **0.88
sweeps with 8 subsets, against 16 full sweeps** — 0.05×, well inside the 0.5×
the criterion asks for. `tests/multiview.rs` asserts that bound, so a change to
the partition cannot quietly spend the acceleration. The 90% target is
load-bearing: the last parts in 10⁶ are exactly where a guarded subset step
stops descending and reports convergence instead, so demanding agreement there
would measure the stopping rule rather than the acceleration.

### A6: the scan

One back projection of weighted residuals, then a correlation with the template
bank: substituting `Δ_i = Σ_j l_ij ρ_j t_c(j)` into `U_c` gives `U_c = Σ_j ρ_j t_c(j)
(Lᵀw)_j` with `w_i = D_i (y_i − λ_i^0)/λ_i^0`, so every candidate's numerator is
read out of a single `Lᵀw`. The Fisher term has no such factorisation — it carries
`Δ_i²` — so `umbra_stats::scan` accumulates it over the rays each template
actually crosses, which is exact rather than approximate: the restriction is to
the support, and `the_footprint_restriction_agrees_with_the_full_sum` holds it to
`1e-5` against the full sum.

`refine_lrt` profiles the amplitude with the exact Poisson likelihood by
bisecting the monotone derivative, and reports
`p = ½ erfc(√(TS/2))` — the one-sided `½δ₀ + ½χ²₁` mixture that the boundary
`α ≥ 0` requires. Using the two-sided `χ²₁` value would double every
significance, and returning the NLL where the log-likelihood belongs flips the
sign of `TS` while leaving `α̂` correct, which is why both are tested against the
literal definitions: 50 random candidates against a brute-force `U`/`I`, and a
golden-section profile against the bisection.

The look-elsewhere inflation that the correction must measure is visible in the
scan before any calibration runs. `the_maximum_under_the_null_has_the_inflated_tail`
draws 200 H0 datasets on the 10×10 model from a normal approximation to the
Poisson counts, scans each, and records the maximum over all candidates: a mean
of **1.72** in σ, over bins `[24, 114, 55, 7, 0, 0]` from 1σ. A single
candidate's `Z` is standard normal under H0 by construction, so the maximum of a
few hundred of them sitting well above 1 is the effect in miniature — the reason
a scan's peak cannot be quoted with a local `p`. The test asserts the shape, not
the rate; the rate that decides M3 comes from the toy campaigns in
`docs/calibration/`, which is where a `10⁵`–`10⁶`-toy sample is affordable.

> **Historical record.** The table below is the measurement that drove the band-gather
> rewrite, not the current status of the 2-D budget. The number CI enforces is recorded
> in `docs/ROADMAP.md` (M3), taken on the runner that enforces it, and the two machines
> are not comparable. Read this as evidence for the optimisation, not as today's timing.

Measured on 10⁶ candidates (`cargo bench -p umbra-stats --bench scan`), with
parallel rays through every voxel — the friendliest geometry the gather can meet:

```text
                total      correlation      spec budget
2-D 1e6 cands   76.9 ms      61.5 ms          50 ms    MISSED (1.23x)
3-D 1e6 cands  131.9 ms     103.9 ms        2000 ms    met (19x under)
```

Both were read with `UMBRA_SCAN_RUNS=25`; the bench reports the fastest of `N`
because on a busy machine the median reports the scheduler. The 2-D row comes
from a window in which the untouched `setup` stage — the transpose and the back
projection, which no optimisation in this section touched — ran at its reference
15.4 ms. The 3-D row comes from a window 1.3x slower than that, so 103.9 ms is
an upper bound and its budget is met either way. The 2-D number gets no such
excuse: at reference conditions it is 61.5 ms.

§6.5 budgets the *scan correlation*, so `ScanResult::timing` splits the two
stages: `setup` is the transpose of `L` and the back projection (≈15 ms at `10⁶`
voxels), `correlate` is the band gather plus the score loop. The 2-D number is
the correlation stage, and it is still a miss.

The first version was 154 ms because the Fisher term gathers per footprint
cell — five gathers per candidate into a transposed operator that is tens of
megabytes at `10⁶` voxels. The scan now runs in **bands**: a band of rows
gathers the union of its cells' incident rays once into a compact array, and
every candidate in the band reads that instead of the operator. Ray-keyed
accumulators keep a ray that crosses several footprint cells as one `Δ_i` —
squaring its per-cell parts separately inflates `I`, and a test comparing the
banded scan against the single-candidate path exists because that bug happened.

Banding bought 154 → 62.7 ms on the budgeted stage. Everything tried since has
been worth about ten percent, and the measurements say why:

- **Band height is not the constraint.** Heights of 4, 8, 16 and 32 rows land
  within noise of each other on the 2-D scene, so shrinking the gathered arrays
  below L2 changes nothing: the loop is not capacity-bound.
- **The per-cell range lookup was worth ~7%.** Packing each cell's entry range
  into one `u64` removed one of two dependent loads, and storing entries inline
  at a fixed stride — so a cell carrying one or two rays needs no range lookup
  at all — added a few percent more. Both are in. Two unit tests assert which
  layout each scene actually takes, because a layout that is silently never
  exercised is a bug that ships.
- **Per-candidate bookkeeping is not the cost.** `z_map`, which does nothing per
  candidate but compare and store, measures *slower* than `scan`, so there is
  nothing to win there. Deferring the amplitude division past the top-k gate is
  kept because it is free, not because it moved the number.
- **Band construction is ~13% of the stage** (≈8–11 ms), so removing it entirely
  would not close the gap either.

What remains is the gather itself: at radius 1 a candidate resolves five cells,
five ray references and five chord lengths. That is the spec's own answer — a
per-detector angular index that bounds the cells a candidate can see, rather
than one bounded by the operator's size — plus a transpose built once per
*system* instead of once per scan.

### A6: nuisance parameters

`umbra_stats::profile` is spec §5.6's "Systematics" panel. Bulk density
`κ_ρ`, flux normalisation `κ_Φ`, per-detector efficiency `κ_ε` and two alignment
offsets `δ` are Gaussian-priored and **profiled**, not marginalised by hand. The
perturbation is linear in every one of them:

```text
X_i(θ) = κ_ρ (X_i⁰ − α T_i) + δ_x Gx_i + δ_y Gy_i
λ_i(θ) = κ_Φ κ_ε,d k_i e^{−X_i(θ)/Λ}
```

with `T = L(ρ ⊙ t)` and `Gx`, `Gy` the path integrals of the density gradient, so
alignment stays inside the same response as everything else instead of
re-voxelising the scene per trial offset. The test statistic is
`2(F_H0 − F_H1)` on the penalised objectives, with `F = −(ln L + ln π)`; each
fit is a damped Newton (Levenberg-damped Gauss–Newton, damping scaled by the
diagonal) on five or six parameters, and the linear solve is a small dense
elimination.

Every derivative is written out, and one test differentiates the objective
numerically and compares all six. That test is the point: a profiler that
finite-differences its objective passes every other test while being the slow
thing it replaced.

Three identifiability lessons are baked into the tests, because each one is a
way to get a confident wrong answer:

- **`Λ` must be short enough for density to matter.** At `Λ = 10³ g cm⁻²` a 2%
  density-scale change moves the rate by 0.06%, and no fit can separate that from
  the flux. The test scene runs at `Λ = 30 g cm⁻²`, where the same change is
  percent-level.
- **One detector makes flux and efficiency exactly degenerate.** They enter only
  as `κ_Φ κ_ε`, so the data cannot tell them apart; a single-detector scene
  resolves the product and leaves the split to the priors. Efficiency is only
  testable with two detectors, which is why the recovery test has two.
- **Unconstrained means *unconstrained*.** An efficiency whose detector carries
  no rays has a flat likelihood and returns to its prior mean to machine
  precision rather than drifting — the test asserts `1e-9`.

Convergence is measured as "the objective can no longer improve relative to its
own magnitude", not "the gradient is tiny". With `Σ y ≈ 10⁸`, an improvement
below `1e-9 F` is below the resolution of the `f64` holding `F`, so a strict
decrease test stops accepting steps long before an absolute gradient threshold
would ever fire.

### A6: look-elsewhere

`umbra_stats::lee` implements both layers of §5.6. `z_map` returns the `Z`
field a scan already walks; `lee_toy(problem, cfg, lee, seed, t)` draws
background-only counts from `λ⁰` and scans them; `LeeCalibration::from_toys`
merges results in any order, because toy `t` depends only on `(seed, t)`. A
worker pool can therefore split the index range and the calibration is
bit-identical — that is the reproducibility criterion, not a hope.

The extrapolation is Gross–Vitells: `p_global(u) = 1 − exp(−⟨N(u)⟩)` with
`⟨N(u)⟩ = p_local(u) + ⟨χ(u₀)⟩ e^{−(u²−u₀²)/2}`, and `χ` the Euler characteristic
of `{Z > u₀}` (`V − E + F` on a 2-D lattice, `V − E + F − C` on a 3-D one).

Both details there are measured rather than assumed, and the first one was wrong
for a while. The count carries no `(u/u₀)^{d−1}` factor: that is the
smooth-`d`-field result, and this scan's excursions are strips — each voxel is
seen by one ray — so their number falls with the local tail. The 10⁵-toy
campaign measured the factor to over-predict by 1.70× at 3.5σ, 1.56× at 4σ and
1.80× at 5σ; without it the model and the toys agree to 0.90–1.01× over 3–5σ. And `⟨N⟩` is a rate, not a probability: at `u₀` it is eight regions per
toy, where the linear form reported `p = 1` across the whole 3–4σ span, while
`1 − e^{−⟨N⟩}` reads 0.87 against the toys' 0.86 at 3σ.

What the tests actually pin: the Euler characteristic on hand-built lattices
(square, ring, disjoint blobs, cube, empty); the Poisson sampler against the
exact pmf bin by bin at `λ = 12` and `λ = 50`, and its mean and variance at
`λ = 12, 30, 50, 1000`; the `χ` scaling law on 240 synthetic `χ²₁` fields,
within a factor of two of the smooth-field prediction; the extrapolation's own
arithmetic — that `p(5σ)` is `1 − e^{−⟨N⟩}` from the upcrossing count, that the
`(u/u₀)` factor stays absent, and that `p(3σ)` is a probability near the toys'
0.86 rather than a clamp at one; and that the calibration is unchanged when its
toys are merged in reverse order.

The law was only ever checked on a plane until the campaign learned a dimension
knob, and a plane is a weak test of it: there an excursion is a strip the ray
runs along, while in a volume it is a sheet the ray cuts through, and the `χ`
closure carries one more term. `UMBRA_LEE_DIM=3` runs the same bench on a cube
with one ray per column, and
[`docs/calibration/lee-3d-40-2e4.md`](calibration/lee-3d-40-2e4.md) records
20 000 toys on a `40³` one: `χ̄(u₀) = 19.60 ± 0.05`, and the model tracks the toys at
1.02×, 1.14×, 1.15×, 1.04× and 1.02× from 3σ to 5σ. The 2 000-toy run before it
read 1.67× at 4.5σ and 0.61× at 5σ on 21 and 5 exceedances — what a tail looks
like when the sample, not the model, is the uncertainty. The volume divides the
search space differently, so its *rates* are not comparable with the plane's; the
ratio is what the law is being checked on.

The `40³` volume could not decide its own criterion, and that was a budget fact
rather than a physics one: a toy costs 10.9 ms there, so the `~1.1 × 10⁷` toys its
interval would need is 32 hours on sixteen threads. The volume default is
therefore `24³`, where a toy costs 2.2 ms and the extrapolation still stays inside
the spec's 20% target, and
[`docs/calibration/lee-3d-24-1e6.md`](calibration/lee-3d-24-1e6.md) spends 42
minutes on `10⁶` toys: 1233 of them clear the model's 4.81σ threshold — rate
1.233e-3, Wilson [1.166e-3, 1.304e-3], inside the ±20% band — so the volume's
rate criterion is **PASS** on its own campaign rather than on the plane's. That
run's `5σ` row is the first in the campaign's history with toys in it (480 above,
1.08×), so the extrapolation there is checked rather than quoted.
`euler_counts_a_tunnel_as_zero` pins
the `− C` term on a block with a column removed (a count without it reads 1 and
calls a tunnel a ball), and `the_extrapolation_holds_on_a_volume` runs the whole
chain — Poisson toys, scan, `χ`, extrapolation — on a `16³` scene.

The criterion the campaign exists to settle now has an answer at its own size.
3 × 10⁵ toys on the plane
([`docs/calibration/lee-2d-3e5.md`](calibration/lee-2d-3e5.md)) put 426 over the
model's 4.87σ threshold — rate 1.420e-3, 5% above nominal, Wilson 95%
[1.291e-3, 1.561e-3], inside the ±20% band — while the extrapolation held to
1.01× at 3σ. That run cost 5.2 hours on sixteen threads over `10⁶` voxels and
scaled only 6.4× over four, which is why the gate sizes its follow-ups instead of
raising the toy count by habit. Repeating that campaign at the same size on a seed
that had never been used
([`docs/calibration/lee-2d-3e5-fresh-seed.md`](calibration/lee-2d-3e5-fresh-seed.md))
lands inside the band again — 441 of 300 000, rate 1.470e-3, Wilson
[1.339e-3, 1.614e-3] — and the two counts differ by 0.5σ of their pooled 867, so
the PASS belongs to the campaign's size rather than to the seed that first
produced it.

The campaign now acts on its own result rather than waiting for a reader. Its
report ends with a machine-readable verdict line, `tools/lee-verdict.sh` reads
it, and the campaign job sizes its confirmation from the report's `needs` field
— the toys the Wilson interval would need before it fits ±20% — rather than from
a constant, because the two dimensions need very different samples: a 2-D `10⁴`
run is about `7 × 10⁴` toys short, while the `40³` volume's 20 000-toy point sat
1.8% inside its band floor and needed `1.1 × 10⁷` — which is why the volume scene
shrank to one whose `needs` (202 245) a job can actually run.
The dispatch is capped at `3 × 10⁵`, the ~230 minutes the job's timeout allows at
the measured 46 ms/toy, and three conditions stop it looping: a confirmation
never confirms itself, a scheduled run only reports, and a sample that already
decides asks for nothing.

`tools/lee-compare.sh` compares the run with
[`docs/calibration/recorded-verdict.txt`](calibration/recorded-verdict.txt),
which holds one line per search dimension: the gate looks the dimension up
rather than assuming the plane, so a volume campaign can record and defend its
own verdict, and a dimension with no line is created by its first *decisive*
verdict rather than by an undecided run. A run with fewer toys than its
dimension's line cannot overturn it, and one that can opens an issue instead of
leaving the change in a log.

`cargo bench -p umbra-stats --bench lee` runs the campaign itself. On the 200²
scene with 200 toys, the anchor is no longer a factor-of-three decision:

```text
                  empirical p(≥ z)   extrapolated      ratio
u₀ = 1.0σ,  z = 3      0.326             0.267          0.82x
u₀ = 2.0σ,  z = 3      0.326             0.310          0.95x
u₀ = 2.5σ,  z = 3      0.326             0.304          0.93x
u₀ = 2.5σ,  z = 4      0.0124            0.0109         0.88x
```

Before the normalisation was fixed this table read 2.9×, 1.7×, 1.3× and 1.4×:
the `(u/u₀)` factor grows with the distance from the anchor, so anchoring low
turned a modelling error into an anchor-sensitivity story. With the factor gone,
`1σ` and `2.5σ` agree with the toys to better than 20%, and the default stays at
`2.5σ` for statistics rather than correctness: a full campaign needs thousands
of excursions to average, and the 1000² scene has 8.1 per toy there.

The published campaign is `1000²` voxels, `10⁵` toys, seed `0xc0ffee`, 4149.9 s
on 4 threads and mean `χ̄(u₀) = 8.119 ± 0.010`, reported at
[`docs/calibration/lee-2d-1e5.md`](calibration/lee-2d-1e5.md). Against that
campaign's own tail the corrected extrapolation reads:

```text
        empirical global p   extrapolated   ratio
z = 3         0.8644             0.8718     1.01
z = 3.5       0.3339             0.3324     1.00
z = 4         0.06343            0.06006    0.95
z = 4.5       0.007845           0.007374   0.94
z = 5         0.000765           0.000687   0.90
```

The honest global `3σ` threshold — where the empirical rate reaches the nominal
`1.35 × 10⁻³` — is `z = 4.85`, not `3.0`: on this scene a local `3σ` peak is
**640×** more common than a global one, which is the whole point of the layer.
The model's crossing is `z = 4.86`, 0.01σ from the toys'.

What it is not: certified at the far tail. The `z = 5` row rests on 76
exceedances in the campaign and the model is 10% under them, so a `5σ` global
`p` here is a model informed by a measurement rather than a measurement. The
campaign runs weekly as a CI artifact for that reason.

A second 10⁵ campaign re-ran the whole thing on a fresh seed after the fix
([`docs/calibration/lee-2d-1e5-fixed.md`](calibration/lee-2d-1e5-fixed.md), seed
`0x51dec0de`, 4598.2 s on 4 CI cores, `χ̄ = 8.120 ± 0.010`), so the table above is
not the sample that diagnosed the fault. It reads 1.01×, 1.00×, 0.95×, 0.95× and
1.04× from 3σ to 5σ, with the model's crossing at 4.87σ against the toys' 4.85σ.
At that threshold 128 of 100 000 toys cleared it — rate 1.280e-3, 5% below
nominal, Wilson 95% [1.077e-3, 1.522e-3] against the ±20% band [1.080e-3,
1.620e-3]. The criterion's box stays unchecked, and the reason is now the
interval's floor missing by 0.3%: three times the toys would halve the
half-width again and decide it. That is a sample-size miss, not a modelling one,
which is the difference the previous FAIL did not have.

What no unit test can pin is the spec's calibration target itself — the global
rate at the model's `3σ` threshold, with the Wilson interval its exceedances
imply. That is the campaign's verdict, not the suite's, and #15 tracks it.

### A7: the parametric void

A7 does not reconstruct a volume; it infers nine numbers — centre, semi-axes and
Z-Y-X Euler angles — under an ellipsoid model. The forward model is the chord of
`chords::chord_len`: a ray crossing the void passes `ℓ(θ)` metres less rock, so
its expected counts are `λ0 exp(κ ℓ)`, and one likelihood evaluation costs
`O(rays)` closed-form intersections with no voxelisation.

The sampler is Goodman & Weare's affine-invariant stretch move over the unit
cube the priors map to, which keeps nine parameters with three different units
from needing nine tuned step sizes. Two things are deliberate rather than
default. First, **the initial ensemble is seeded by a coordinate hill-climb**,
not drawn across the prior: this posterior sits roughly 1.2 × 10³ nats above a
random prior draw, and an ensemble spread over the whole box samples the prior
instead of climbing — every uphill stretch proposal is rejected, and the chain
settles at the prior's own width (measured before the fix: the recovered
y-centre sat at 0.42 against an injected −0.1). Seeding a tight ball around the
climbed point fixes it without touching the target. Second, **the diagnostics
are a gate**: `Ensemble::summary` returns `None` unless split-`R̂` ≤ 1.1, and
`tau` reports the integrated autocorrelation time by Sokal's window. A wide
interval from an unmixed chain is a confident answer to the wrong question.

On a synthetic two-beam scene (450 rays, λ₀ = 1000, κ = 0.4 m⁻¹, exact Poisson
counts) the sampler recovers the injected centre to within 0.015 m and the
semi-axes to within 0.02 m, with split-`R̂` = 1.00 and τ ≈ 1.3. The question #108
could not answer — do the intervals cover at their stated rate? — is measured in
`crates/umbra-infer/tests/coverage.rs` (`--release --ignored`): over 100 random
voids, 100/100 converged and the 16–84th percentile intervals covered
**398 of 600** parameters, **66.3%**, against the nominal 68.27% (a 40-void
sample of the same run gave 64.2%, which is why the criterion's 100 is the
number recorded). That is
parameter coverage, not the voxel-σ coverage the Laplace bars were measured on
(7.1%); the two are different objects, and comparing them directly would be the
category error the roadmap's exit criterion is careful about.

**Evidence** is nested sampling over the same unit cube, with slice moves rather
than the stretch move: a dead point must be replaced by a draw from the prior
*truncated* at its likelihood, which is what a slice can do and a posterior
sampler cannot. The check is a brute-force grid, not a self-consistency test: on
three independent Gaussian parameters (mean 0.5, sd 0.1) the nested `ln Z` agrees
with a 140³ midpoint grid and with `3 ln(0.1√(2π))` to better than 0.2, at
`live = 400` and `lnZ_err ≈ 0.11 ≈ √(H/N)`. The flat-likelihood case returns the
prior volume, `ln Z = 0`. For the injected void above, `ln Z = −199567 ± 0.39`
after 2728 dead points and the Bayes factor against no void is `ln BF = 433`.
That number answers a different question from A6's frequentist `Z` — it compares
two models' predictive performance — and the doc comment on
`Problem::log_bayes_factor` says so where a caller will read it.

**Cost** is measured, not assumed: one likelihood for 4050 rays takes **0.455 ms**
in release (112 ns/ray), inside the spec's 1 ms. The first version took 1.07 ms
because it evaluated `ln μ` per ray; `Σ n ln λ0` is constant in θ, so dropping it
removed one `ln` per ray and halved the cost. `crates/umbra-infer/tests/coverage.rs`
keeps the bound as an assertion under `--release --ignored`.

**In the browser** the same sampler runs against the scene's own physics rather
than `λ0 exp(κℓ)`: a proposed ellipse shortens each ray's path through rock by
its chord, so that ray's opacity becomes `X_ref − ρ_bulk ℓ` and `ray_lambda`
returns the expected counts there. The built operator is a 2-D slice, so the
out-of-plane centre and angles are held at zero and `semi_z` fixed — an
ellipsoid's in-plane chord does not depend on its out-of-plane semi-axis, which
makes the model exact for this geometry rather than a projection of it. What is
*not* exact is the shape: the default scene's void is a capsule, and A7 fits one
axis-aligned ellipse, so the card states that it is an approximation and prints
split-`R̂` and τ beside the intervals. The task is gated the same way as the
native sampler: a chain above `R̂ = 1.1` reports no interval at all.

The same task computes the evidence, so the Bayes factor is shown rather than
left in a doc comment: 64 live points over the same prior and likelihood, and
`ln BF` against no void printed with the warning that it answers a different
question from A6's `Z`. At this scene size the whole task — 400-step ensemble
plus 4000-iteration nested run over 32 rays — takes **0.5–0.6 s** round trip in
the browser check (604 ms and 530 ms on two runs), which is why it did not need to be split into a second task with
progress events: a sub-second call has no progress to report. The fitted
ellipse's median is also stroked on the density view as a white dashed contour;
at 0.5 m voxels a 1 m void is about two voxels across, so the contour is a few
antialiased pixels, and the browser check counts them (a missing overlay and a
black canvas both fail it).

### A12: event-level Monte Carlo

`λ` is a closed form, so nothing in the pipeline up to here would notice if the
arrival process it describes were wrong. `umbra_physics::event_mc` samples that
process instead: pick a ray cell, draw the muon's energy from the flux, look up
the opacity its cell crosses, and keep the event when the energy clears
`E_min(X)`. The survivors per cell are then `Binomial(n_i, p_i)` with
`p_i = Φ(>E_min)/Φ(>E_cut)`, whose expectation is proportional to `k_i p_i` —
which is `λ`.

Two details are measured rather than assumed, and both were wrong first.

**The cell weight carries the cut flux.** Picking a cell by acceptance `k_i`
alone looks right and is not: each cell's spectrum is normalised by its *own*
`Φ(>E_cut, θ_i)`, so with the cut at 1 GeV the zenith leaked into the shape and a
million-event χ² read **6063** on 14 degrees of freedom. Weighting by
`k_i Φ(>E_cut, θ_i)` — how often the sky sends a muon above the cut through that
cell — brought it to 490, and the rest was the energy sampler.

**The cut belongs at the table floor.** With `E_cut = 1 GeV`, a cell that clips
a corner of the grid crosses about 1 m of rock, so its `E_min` is 0.6 GeV — below
the cut. Every event it draws is above its threshold, its survival saturates at
one, and its share of survivors is over-stated against `λ` by
`Φ(>0.6)/Φ(>1) ≈ 1.18`. The default cut is 0.1 GeV, the table's own floor, which
no `E_min` in this app's scenes can sit below.

**The energy draw inverts `Φ`, not a second model of it.** The CDF is built from
the same integral-flux column `λ` uses, at 512 log-spaced nodes per cell, and
each event inverts it in log energy. An earlier version bisected `Φ` 20 times per
event: exact, and 999 ms for 65 536 events against a 300 ms budget. The table
costs `bins × 512` flux lookups once (12 ms for 32 cells) and turns the inversion
into a ten-step binary search; 65 536 events now take **93 ms**.

Measured against the forward model on the forward crate's own scene — opacity
taken by walking the grid with the DDA rather than by reading `L`, so the two
paths share the scene and not the operator:

```text
after the cut and weight fixes
events     survivors   χ²    df    p
10⁵        38 651      15.34  14  0.355
10⁶        385 632     23.08  14  0.059
```

`tests/event_mc.rs` asserts `p > 0.01` at both sizes; the 10⁶ row is the one the
issue's criterion is recorded against, and runs under
`--release --ignored`. The test compares the *distribution* across cells with the
total matched, because the absolute rate is the flux normalisation's and the
sampler uses it only as a weight.

What the tracks are: one flat `f32` buffer, `TRACK_STRIDE = 9` — detector,
origin `x y z`, direction `x y z`, energy in GeV, opacity in g cm⁻². The stride
crosses the WASM boundary with the buffer so the renderer reads it instead of
assuming it, and `EVENT_MC` transfers the tracks and the per-cell histogram as
one move each. In the browser each track is clipped to the scene and drawn at a
brightness set by its energy.

**The rain is animated, and the animation is measured.** The sample streams in
over 60 frames; each frame paints its batch into one pixel buffer and puts that
buffer to the canvas, so the work per frame is the batch rather than the whole
sample. Measured in headless Chrome with `--disable-gpu` — the 2D canvas path,
not a GPU claim — the default scene's 15 763 survivors paint in **1.2 ms per
frame, median of 60**, against the 16.7 ms a 60 fps frame allows. `check-browser`
waits for the reveal to finish (a half-drawn rain is not a failure), reads the
median frame cost off the panel, and fails above 16.7 ms. It is still not WebGL
and still not a device frame rate: the number is this renderer's cost on the
check's machine, and the caption on the page says so rather than implying more.
`prefers-reduced-motion: reduce` paints the finished picture in one pass, with
no loop at all.

**The Observatory draws the experiment rather than a second reconstruction.**
The grid, the solids the scene declares, the detector and its angular fan, and
one bar per ray cell — from the same scene document the pipeline runs on, so a
move cannot describe a detector the physics is not using. A pointer drag and a
native range slider are the same control: the slider is the keyboard and
screen-reader path, the position is printed and announced in a `role="status"`
line, and the schematic repaints on the same frame. 400 ms after the detector
settles, the page rebuilds on the new document; the panel's own chain
(`BUILD_SYSTEM` → `EXPECTED` → `SIMULATE`) is what makes scrubbing possible at
all, and a detector move costs **20.7 ms** round trip against the 100 ms the
panel is held to.

Two failures found by that check are worth recording, because both are about
the bus rather than about drawing. The pool schedules any task on any free
worker, and a worker's `SIMULATE` state lives only in the worker that built its
`EXPECTED`. A cached `EXPECTED` therefore hands back a key whose state no
worker holds, and the next task fails with `unknown_system` or `unknown_counts`
— which is exactly what happened once the panel ran its chain beside the page's.
The panel now runs on its own worker with a cache that never stores, and the
page's chains are serialised, so two of them never interleave. A content key is
not a promise that a worker remembers the key.

What it does not model: L2's angular blur and soft-particle background (the
events are L1), and multiple scattering along the track. Both are forward-model
features the MC would have to reproduce before it could validate L2 rather than
L1.

## Why these, and how they relate

The classical muography method is filtered back projection, which assumes
unlimited-angle data and a linear model. Neither holds here: detectors sit in a
few places (limited angle, sparse views) and counts depend nonlinearly on opacity.
So the portfolio spans three families:

1. **Classical Poisson reconstruction** (A1) — the lineage baseline. Note the
   terminology correction: MLEM/OSEM solve *emission* models `y ~ Pois(Aρ)`. Muon
   counts are *transmission*-type, decreasing with opacity, so the matching family
   is the ML-transmission methods in A1. A2/A3 handle the full flux law.
2. **Regularised nonlinear inversion** (A2–A5) — TV, one-sided sparsity, learned
   priors. A4 encodes the physical fact that cavities only remove material, which
   is the single biggest win available for anomaly recovery.
3. **Inference and decision** (A6–A11) — is it real (A6, A8), what is it (A7),
   where to look next (A9), what can never be known (A10), how sure are we (A11).

A12 exists to validate the expected-count model against simulated events; A13 is
the amortised-inference stretch goal.

## Shared kernels

Everything reduces to a handful of operators, which is why the workspace is small:

| Kernel | Used by |
|---|---|
| `L x` (opacity) | A1–A5, A6, A9, A10, A12 |
| `Lᵀ y` (back projection) | A1–A5, A6 (scan), A10 (PSF) |
| `Lᵀ s` correlated with a template | A6 — the entire multi-scale scan is one back projection plus separable correlations |
| Asimov `TS_A` | A6, A8, A9 |
| Angular blur convolution | L2 forward, its own adjoint |

## Novelty, stated carefully

Each method exists in the literature. The contribution is (i) one browser-native,
interactive platform exposing the chain from physics to calibrated decision to
experiment design; (ii) the one-sided anomaly prior, Euler-characteristic trial
factors and Asimov-utility detector placement applied to muography; (iii) a
transparent solver and calibration comparison. Verify the literature before
publishing the word "first" anywhere.

## References

Lange & Carson (1984); Erdoğan & Fessler (1999); Nocedal & Wright (2006);
Rudin, Osher & Fatemi (1992); Chambolle & Pock (2011); Beck & Teboulle (2009);
Venkatakrishnan et al. (2013); Romano, Elad & Milanfar (2017); Cowan et al.
(2011); Gross & Vitells (2010); Goodman & Weare (2010); Skilling (2006); Wald
(1945); Chaloner & Verdinelli (1995); Nemhauser et al. (1978); Fessler & Rogers
(1996); Talts et al. (2018); Cranmer, Brehmer & Louppe (2020); Lemos et al.
(2023).
