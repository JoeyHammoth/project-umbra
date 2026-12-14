# Contributing

**Canonical document:**
[`CONTRIBUTING.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/CONTRIBUTING.md)
— the full checklist, the licensing rules and the response expectations.

## The shape of the work

Issues are **tracer-bullet slices**: a narrow path through every layer it touches,
demonstrable on its own, sized to one session. Each issue names what blocks it, so
the frontier is whatever has no open blockers. Look for
[`good first issue`](https://github.com/JoeyHammoth/project-umbra/issues?q=is%3Aopen+label%3A%22good+first+issue%22)
or [`help wanted`](https://github.com/JoeyHammoth/project-umbra/issues?q=is%3Aopen+label%3A%22help+wanted%22).

Branches: `<type>/<issue>-<slug>` — `feat/12-2d-dda-traversal`.
Commits: conventional and imperative — `feat(forward): build CSR path lengths with 2-D DDA`.

## Before opening a pull request

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash tools/check-licensing.sh
bash tools/check-assets.sh
cd web && npm test && npm run typecheck && npm run build
```

Numeric work also needs: a kernel test with boundary cases, an oracle parity test
when a reference value exists, the adjoint identity for any new linear operator, and
a `criterion` benchmark if the kernel is on an interactive path.

## House rules

1. No science in the façade. `umbra-wasm` marshals; algorithms live where they can
   be tested natively.
2. Respect `core ← physics ← forward ← {recon, stats, infer, design, vis} ← wasm`.
3. Determinism: every draw comes from `H(sceneKey, taskKind, index)`. Run-to-run
   variation is a bug; a URL that does not reproduce its universe is a bug.
4. No panics across the boundary: return `Result`, map it to the discriminated
   union.
5. Budget the bytes. Check the gzip budgets before adding an eager dependency.

## Pull request description

State acceptance criteria copied from the ticket, evidence that the claim is true
(test output, benchmark delta, screenshot), and whether the merge is a one-way or
two-way door.
