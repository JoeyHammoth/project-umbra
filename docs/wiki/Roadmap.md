# Roadmap

Milestones are ordered so that each one leaves something demonstrable. Every
ticket is an issue, and every issue says what blocks it.

**Canonical document:**
[`docs/ROADMAP.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/ROADMAP.md)
— the exit criteria and the measurements behind each tick. Spec §11 is the
roadmap of record.

| Milestone | Deliverable |
|---|---|
| **M0 — Foundation** | Workspace, gates, documentation, wiki |
| **M1 — Physics core** | Flux and range tables, 2-D DDA builder, L0/L1 forward model, Poisson simulator, oracle parity |
| **M2 — Reconstruction** | A1–A4 plus Fisher/Laplace error bars |
| **M3 — Detection** | A6 scan, exact LRT, Asimov, look-elsewhere, nuisance profiling, A8, A11 |
| **M4 — Inference and design** | A7 posterior and evidence, A9 placement, A10 visibility |
| **M5 — Web experience** | ComputeBus, Observatory, URL codec, PWA |
| **M6 — Hardening** | Accessibility, payload budgets in CI, calibration report, Pages deploy |

## Where it stands

M0–M4 are complete: the look-elsewhere rate criterion passes on the plane and on
the volume, and A7, A9 and A10 are ticked in the roadmap. M5 (web experience) is
complete — the Detect, Design and Characterise views, the corner plot, the
posterior volume, SIMD/non-SIMD module selection and the WebGPU → WebGL2 → 2D →
static renderer ladder are in and driven by the browser check (the WebGPU branch
itself is guarded but could not be exercised on headless SwiftShader). M6
(hardening) is in progress; the open M6 item is benchmark regression thresholds.

## Dependencies, in words

M1 had to land before any solver: every later milestone consumes `L` and `λ`. With
those in place, M2 and M3 proceed in parallel; M4 needs M3's templates; M5 depends
on a stable façade, not on M4.

## What is deliberately not planned yet

A learned amortised model (A13) stays a stretch: it would need training data this
repository would have to generate and check, and the portfolio is not blocked
without it. Anything that needs a server is out of scope by design — the published
site has no backend.
