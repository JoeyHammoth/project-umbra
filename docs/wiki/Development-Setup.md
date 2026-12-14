# Development Setup

**Canonical document:**
[`docs/DEVELOPMENT.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/DEVELOPMENT.md)
— every command, the offline tooling and the calibration campaigns. This page is
the short version.

## Toolchains

| Tool | Version | For |
|---|---|---|
| Rust | stable, pinned by `rust-toolchain.toml` | compute core |
| `wasm32-unknown-unknown` | — | `umbra-wasm` |
| Node.js | 20.19+ or 22.12+ (22 in CI) | front end — Vite 8's floor |
| `wasm-bindgen-cli` | 0.2.130, matching `Cargo.lock` | local wasm bundles |
| Python | 3.10+ | reference oracle and table generation |

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
```

## Everyday commands

```bash
cargo test --workspace
cargo run -p umbra-cli
cd web && npm ci && npm run dev     # compiles wasm first, then Vite
```

## The gates CI runs

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash tools/check-licensing.sh
bash tools/check-assets.sh
cd web && npm test && npm run typecheck && npm run build
cd web && npm run check:budget      # spec §7.7 payload budgets on a real build
cd web && npm run check:browser     # headless Chrome over the built bundle
```

Gates are not advisory. If a gate fails, fix the cause — never the assertion, and
never with an allow attribute.

## Layout

```text
crates/   Rust compute core
web/      React + TypeScript front end (contract in src/compute/protocol.ts)
docs/     architecture, physics, algorithms, roadmap, ADRs, calibration, wiki sources
source/   the design spec and the original CT lab — reference only, never imported
```

## Regenerating the README banner

The banner and social preview are generated and committed, not fetched:

```bash
node tools/make-banner.mjs
```

It writes `.github/assets/banner-dark.svg`, `banner-light.svg` and
`social-preview.png`, and fails if the palette no longer meets AA contrast. The
social preview itself is uploaded by hand in the repository's settings.

## The wiki

The pages you are reading are authored in `docs/wiki/` and published by
`.github/workflows/wiki-sync.yml` on a push to `main` that touches that folder.
Edit them in a pull request like any other file; do not edit the wiki directly, or
the next sync overwrites it.
