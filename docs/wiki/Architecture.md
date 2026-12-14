# Architecture

A static, serverless web app: a Rust compute core compiled to WebAssembly, a
TypeScript front end, and no backend.

**Canonical document:**
[`docs/ARCHITECTURE.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/ARCHITECTURE.md)
— layers, task graph, the Rust ↔ TypeScript contract, budgets and invariants. This
page is the one-screen version.

## Layers

| Layer | Owns | Must not |
|---|---|---|
| Presentation (React 19) | Layout, controls, narrative, accessibility | Perform numerics |
| Rendering (Three.js, canvas, plots) | Scene, volume rendering, plots | Own state |
| State (URL codec, task results) | Scene, detectors, exposure, UI | Call WASM directly |
| Orchestration (`ComputeBus`) | Scheduling, caching, cancellation | Contain science |
| Compute (Rust → WASM) | Physics, solvers, statistics, design | Touch the DOM |
| Offline tooling (Python, CLI) | Tables, oracle, datasets, benchmarks | Ship to the browser except as assets |

## The crate rule

```text
core ← physics ← forward ← {recon, stats, infer, design, vis} ← {wasm, cli}
```

A cycle is a build error, not a design discussion. A helper two siblings need goes
one level lower; there is no `utils` crate.

## Why a browser can do this

The problem is data-starved, not compute-starved. A default 3-D scene is 64³
voxels over a few thousand ray cells; a matvec of that size is a few milliseconds
in WebAssembly. Parallelism is **task-parallel** — chains, bootstrap replicates,
null toys — so no `SharedArrayBuffer` and no cross-origin isolation are needed,
which is what lets GitHub Pages serve it.

## Task graph

`BUILD_SYSTEM → EXPECTED → SIMULATE → {RECON, SCAN, MCMC, EVENT_MC}`, with `DESIGN`
and `PSF` hanging off the system. Every task has a content key; a changed node
invalidates its descendants; cancellation is checked every few milliseconds so the
UI stays responsive.

## Budgets (targets, not results)

| Budget | Target |
|---|---|
| Landing route JS | ≤ 250 KB gzip |
| WASM core | ≤ 700 KB gzip |
| Slider → redraw | ≤ 100 ms (2-D), ≤ 400 ms (3-D) |
| Lighthouse accessibility | ≥ 95 |

The first two are enforced on every build by `web/scripts/check-budget.mjs`.
