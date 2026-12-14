# AGENTS.md

How to change this repository safely. The README explains what the project is;
this file explains how to work on it.

## Commands (run from the repository root)

- Rust tests: `cargo test --workspace`
- Rust gates: `cargo fmt --all --check` · `cargo clippy --workspace --all-targets -- -D warnings`
- Web tests: `cd web && npm test` (about 2 s; the whole suite is one command)
- Web typecheck: `cd web && npm run typecheck`
- Web build: `cd web && npm run build` (compiles the wasm core first, then bundles)
- Browser gate: `cd web && npm run build && npm run check:browser` (needs Chrome; `CHROME_PATH` if it is not on `PATH`)
- Payload budgets: `cd web && npm run check:budget` (after a build)
- Licensing and assets: `bash tools/check-licensing.sh` · `bash tools/check-assets.sh`
- Regenerate the README banner and social preview: `node tools/make-banner.mjs`
- Publish `docs/wiki/`: `bash tools/sync-wiki.sh` (needs `GH_TOKEN`; ask first)

## Layout

| Path | Holds |
|---|---|
| `crates/` | The Rust compute core: ten crates, `umbra-core` at the bottom, `umbra-wasm` and `umbra-cli` at the leaves |
| `web/` | React + TypeScript front end; the Rust ↔ TypeScript contract is `web/src/compute/protocol.ts` |
| `docs/` | Architecture, physics, algorithms, roadmap, ADRs, calibration reports, wiki sources, diagrams |
| `source/` | The design specification and the original CT lab — reference material, never imported into a build |
| `tools/` | Scripts: licensing and asset gates, the Python oracle, the banner generator, the wiki sync |

## Generated, do not hand-edit

- `web/src/wasm/` — `wasm-bindgen` output, rebuilt by `npm run build:wasm`.
- `web/dist/` — the bundle. Fix the source.
- `.github/assets/banner-*.svg`, `.github/assets/social-preview.png` — run `node tools/make-banner.mjs`.
- `crates/umbra-recon/tests/golden/default.json` — regenerate with `cargo run -p umbra-cli -- golden`, and say in the pull request what moved.
- `crates/umbra-forward/tests/fixtures/oracle/` — regenerate from `tools/oracle`.
- `docs/wiki/` is the source of truth for the wiki; never edit the wiki directly, the next sync overwrites it.

## Rules

1. Respect the dependency rule: `core ← physics ← forward ← {recon, stats, infer, design, vis} ← {wasm, cli}`. A helper two siblings need goes one level lower.
2. No science in `umbra-wasm`. It marshals and nothing else.
3. Every linear operator gets the dot-product (adjoint) test; every numeric kernel gets a boundary-case test.
4. Determinism is a feature: seeded streams are `H(sceneKey, taskKind, index)`, and a URL must reproduce its universe.
5. A gate is not advisory. Fix the cause, never the assertion, and never silence a lint.
6. Design tokens and the theme live in `web/src/tokens.css` and `web/src/theme.ts`. Do not hard-code a colour or a duration in a component.
7. New files under `web/public/`, `docs/assets/` or `crates/*/tests/` need a licence/provenance entry; `bash tools/check-licensing.sh` names the line to add.
8. Ask before: adding a dependency, changing CI, editing `LICENSE`, `SECURITY.md` or `CODE_OF_CONDUCT.md`, or pushing to the wiki.

## Definition of done

- The gates above run and pass, or the pull request says which one could not run and why.
- Docs and the glossary are updated where behaviour or vocabulary changed.
- A pull request states acceptance criteria and evidence (a failing-then-passing test, a benchmark delta, a screenshot), and whether the merge is a one-way door.
