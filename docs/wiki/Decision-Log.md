# Decision Log

Architecture decision records live in
[`docs/adr/`](https://github.com/JoeyHammoth/project-umbra/tree/main/docs/adr). Each
names the rejected alternatives and the cost of the choice, so the reasoning can
be argued with rather than guessed at. This page summarises them; the files are
the record.

## 0001 — Static client-side app with a Rust/WASM compute core

**Accepted.** Zero running cost, offline-capable, reproducible URLs, and Rust
numerics that are natively testable and benchmarkable. Costs: browser memory and
threading ceilings, a WASM cold-start payload, and two toolchains plus a versioned
FFI contract. Rejected: server-side compute (cost and operations), TypeScript-only
numerics (cannot hold the latency budget), Pyodide (payload and FFI overhead).

## 0002 — Crate layering and a thin WASM façade

**Accepted.** `core ← physics ← forward ← {recon, stats, infer, design, vis} ← {wasm, cli}`.
Algorithms stay natively testable; the Cargo graph becomes the architecture
diagram; cycles are build errors. Costs: ten manifests to keep in step, and shared
types need care up front.

## 0003 — Content-addressed tasks and seeded RNG streams

**Accepted.** Task cache keys are hashes of inputs; random streams are
`H(sceneKey, taskKind, index)`; exposure uses checkpointed binomial bridging.
Reproducibility then does not depend on worker count or scheduling order. Costs: the
hash must cover every input (a missed one means a stale cache hit), the RNG must be
implemented in-crate and vector-tested, and bridging needs memory per ray cell.

## Open questions

- Whether the "Turbo" `wasm-bindgen-rayon` build is worth its cross-origin
  isolation requirement, or whether task-parallelism stays sufficient.
- What a calibrated mobile frame budget should be: the device criterion for the
  3-D track view is still open on real phones, because the harness measures a
  software rasteriser.
