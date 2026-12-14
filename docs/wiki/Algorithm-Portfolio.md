# Algorithm Portfolio

The point is not one solver. It is a family, compared on identical data, with each
method's failure mode visible.

**Canonical document:**
[`docs/ALGORITHMS.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/ALGORITHMS.md)
— what each method buys, its status, and the measurements behind the status. This
page is the index; where the two disagree, the canonical document is right.

| ID | Method | Crate |
|---|---|---|
| A1 | Transmission EM family (Lange–Carson, OSTR, SPS) | `umbra-recon` |
| A2 | Nonlinear Poisson MAP, Huber TV, L-BFGS-B | `umbra-recon` |
| A3 | Opacity inversion + Chambolle–Pock PDHG | `umbra-recon` |
| A4 | Reference-anchored one-sided sparse deviation (FISTA) | `umbra-recon` |
| A5 | Plug-and-play with a learned denoiser | `umbra-recon` |
| A6 | Profile-likelihood scan, Asimov, Euler-characteristic look-elsewhere | `umbra-stats` |
| A7 | Analytic-chord MCMC + nested sampling | `umbra-infer` |
| A8 | Sequential GLR / SPRT, time-to-5σ | `umbra-stats` |
| A9 | Asimov utility, greedy submodular placement | `umbra-design` |
| A10 | Fisher maps, local PSF, Lanczos modes, coverage roses | `umbra-vis` |
| A11 | Laplace covariance, parametric bootstrap, SBC | `umbra-stats` |
| A12 | Event-level muon Monte Carlo | `umbra-physics` |
| A13 | Amortised simulation-based inference (ONNX) | offline, stretch |

## Three families, and why

1. **Classical Poisson reconstruction (A1)** — the lineage baseline. Note the
   terminology: MLEM/OSEM solve *emission* models; muon counts are
   *transmission*-type, decreasing with opacity, so the matching family is
   ML-transmission.
2. **Regularised nonlinear inversion (A2–A5)** — TV, one-sided sparsity, learned
   priors. A4's constraint "voids only remove material" is the single biggest win
   for anomaly recovery.
3. **Inference and decision (A6–A11)** — is it real (A6, A8), what is it (A7),
   where to look next (A9), what can never be known (A10), how sure are we (A11).

## Shared kernels

Everything reduces to `Lx`, `Lᵀy`, the template-correlated back projection, the
Asimov statistic and the angular blur. That is why the workspace is ten small
crates rather than ten research codes.

## Novelty, stated carefully

Each method exists in the literature. The contribution is one browser-native
platform exposing the chain from physics to calibrated decision to experiment
design, and a transparent comparison. Verify the literature before publishing the
word "first".
