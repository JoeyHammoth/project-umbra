# Development

## Codespaces

The shortest path on a machine without the toolchain: on GitHub choose **Code →
Codespaces → Create codespace on main**. `.devcontainer/devcontainer.json` builds
the environment from the Rust devcontainer image and adds the Node 22 feature;
its `postCreateCommand` runs `.devcontainer/post-create.sh`, which installs the
`wasm32-unknown-unknown` target, installs `wasm-bindgen-cli` at the version
`Cargo.lock` resolves (read from the lockfile, not copied), and runs `npm ci` in
`web/`. Then run `npm run dev` in `web/`; port 5173 is forwarded.

The container does not install Chrome, so the headless browser gate
(`npm run check:browser`) needs a desktop machine with Chrome, or a Chrome
binary installed in the container yourself. The Rust and web unit tests do not
need it. The native setup below remains the path for a full local toolchain.

## Prerequisites

| Tool | Version | Needed for |
|---|---|---|
| Rust | stable (pinned by `rust-toolchain.toml`) | compute core |
| `wasm32-unknown-unknown` target | — | building `umbra-wasm` |
| Node.js | 20.19+ or 22.12+ (22 LTS used in CI) | front end — Vite 8's `engines` floor |
| GNU Make | available on `PATH` (see below on Windows) | `make` targets |
| Chrome or Chromium | on `PATH` or set `CHROME_PATH` | browser round-trip check |
| `wasm-bindgen-cli` | 0.2.130 | local `.wasm` bundles |
| Python | 3.10+ | reference oracle and table generation |

On Windows Git Bash, install GNU Make first and reopen the shell:

```bash
choco install make           # or: winget install ezwinports.make
```

Then install the remaining toolchain and dependencies from the repository root:

```bash
make setup
```

`make setup` adds the `wasm32-unknown-unknown` target, installs
`wasm-bindgen-cli` 0.2.130 when the version on `PATH` does not match, and runs
`npm ci` in `web/`.

## Commands

The gate list lives in the root [`Makefile`](../Makefile) and is the same list CI
runs. `make check` from the repository root runs every gate:

```bash
make check          # fmt, lint, native tests, licensing, assets, links, web gates
make setup          # install the toolchain pieces and web dependencies
make fmt
make lint
make test
make licensing
make assets
make links
make web            # web-test, web-build, web-budget, web-browser
make web-browser    # needs Chrome on PATH or CHROME_PATH
```

Set `CHROME_PATH` when Chrome is not on `PATH`; on Git Bash the usual value is
`/c/Program Files/Google/Chrome/Application/chrome.exe`:

```bash
CHROME_PATH="/c/Program Files/Google/Chrome/Application/chrome.exe" make web-browser
```

The individual development commands below are still useful while working.

```bash
# Rust
cargo build --workspace                      # native
cargo test --workspace                       # unit + integration tests
cargo run -p umbra-cli                       # workspace smoke check
cargo bench -p umbra-recon --bench portfolio   # A1–A4 per-step cost + wall-clock to shared fit target
cargo bench -p umbra-stats --bench scan        # A6 scan vs its spec §5.11 budget (50 ms 2-D / 2 s 3-D)
cargo bench -p umbra-stats --bench lee         # LEE calibration campaign (weekly/dispatch in CI)
cargo build -p umbra-wasm --target wasm32-unknown-unknown --release

# Docs
node tools/check-links.mjs                   # relative Markdown links (no network)
node tools/check-links.mjs --external        # external URLs (weekly schedule only)

# Web
cd web
npm ci                                       # lockfile committed
npm run dev                                  # compiles wasm core first, then Vite
npm test                                     # worker bus, caches, plot geometry, verdict parser
npm run typecheck
npm run build                                # wasm + tsc + vite
npm run build:wasm
npm run check:browser                        # headless-Chrome round trip; needs Chrome on PATH
npm run check:budget

# The same round trip, adding this machine's frame cost to a series. `?perf=1`
# draws 180 further frames and reports the paint cost; the record is what turns
# those numbers into a trend, since a runner's number is not a gate.
PERF_RECORD=../target/perf/runs.jsonl RUNNER_NAME=this-laptop npm run check:browser
npm run preview
```

The `.wasm` output is not committed. The web app loads it from the build
directory; `wasm-bindgen` generates the JS glue beside it.

## Repository layout

```text
crates/          Rust compute core (see docs/ARCHITECTURE.md)
web/             React + TypeScript front end
docs/            Architecture, physics, algorithms, roadmap, ADRs
source/          Design spec (unmodified) and the original CT lab
.github/         CI, templates, dependabot
```

`source/` is reference material. `source/ctlab` is the original teaching lab the
ray-integral picture comes from; it is preserved as-is and is what the Python
oracle parity tests compare against. Do not import it into the build.

The lab keeps its own `Pipfile` and `Pipfile.lock` (Python 3.8, 2020-era
packages). Dependabot scans that lock because it is in the repository, and the
advisories it reports there are dismissed as tolerable risk rather than patched:
the tree is preserved as-is, nothing in this project builds or imports it, so no
advisory in it is reachable from the shipped app — and moving the pin would be an
upstream change to a file this repository has not edited since it was imported.
Clearing them is a reason to revisit that contract, not a reason to patch the lab
in place.

Forking the lab into a second, maintained tree was considered and declined. The
fork would not buy a clean alert list: nothing here builds or tests the lab, so a
regenerated lock would have no job to notice it going stale, and the next
advisory would reopen the same question. Its cost is a second 44-file, 1.9 MB
copy of reference material that `source/ctlab` already is, plus the provenance
question of which copy the docs cite. If the lab is ever rebuilt as a working
oracle, that is a new tree with tests and a job of its own — not a pin bump on a
preserved file.

## CI

The root `Makefile` is authoritative: `make check` from the repository root is
the local equivalent of the required gates, and CI calls the same targets.

`.github/workflows/ci.yml` runs on every push and PR:

1. **Rust gates** — `make fmt`, `make lint`, `make test`, then the portfolio and
   scan benchmarks and a standalone `umbra-wasm` release build.
2. **Licensing** — `make licensing`, which runs `bash tools/check-licensing.sh`:
   every manifest declares a licence; every non-Rust file under
   `crates/*/tests/` is registered in `tools/fixture-origins.txt` (a
   `third-party` fixture must also be named in `THIRD-PARTY-NOTICES.md`); every
   file under `web/public/` is covered by spec §8.4; and every file under
   `docs/assets/` is registered in `tools/doc-asset-origins.txt`.
3. **Asset integrity** — `make assets`, which runs `bash tools/check-assets.sh`:
   every versioned asset directory matches its `manifest.json`.
4. **Web build** — `make web-test`, `make web-build`, `make web-budget` and
   `make web-browser`; then a Lighthouse accessibility audit on the built page.
5. **Docs links** — `.github/workflows/docs-check.yml` runs the `make links`
   target (`node tools/check-links.mjs`), checking every relative Markdown path
   on each PR with no network request. External URLs are checked by the same
   script with `--external` on the weekly schedule only (ADR 0004).

Gates are not advisory: fix the cause, never the assertion.

## Offline tooling

The table generator, oracle parity runner and SBC dataset dumps are `umbra-cli`
subcommands. Their outputs are versioned assets checked into
`web/public/tables/<version>/`, never generated at build time.

```bash
cargo run -p umbra-cli -- gen-flux            # writes flux.bin + manifest.json
cargo run -p umbra-cli -- scene              # load, validate and report the default scene
cargo run -p umbra-cli -- golden             # regenerate the golden dataset
cargo run -p umbra-cli -- selftest           # load the default scene, evaluate L1, check the adjoint
cargo run -p umbra-cli --release -- bench    # build + forward-model timings

# Calibration campaigns (A11). Both write a report with a machine-readable
# verdict line; the recorded runs live in docs/calibration/.
cargo run -p umbra-cli --release -- sbc --engine a2 --draws 100 --posterior 100 \
    --seed 7 --report docs/calibration/sbc-a2-2d.md
cargo run -p umbra-cli --release -- bootstrap --engine a2 --datasets 40 \
    --replicates 60 --seed 7 --report docs/calibration/bootstrap-a2-2d.md

# The field posterior A11 was waiting for: HMC on A2's own potential. The step
# size matters more than it looks — 2 000 draws per voxel converge, and 400
# reports `R̂` 1.000 while fitting the data 5 900 nats worse than the truth.
cargo run -p umbra-cli --release -- posterior --datasets 3 --steps 6000 \
    --thin 3 --warmup 1000 --report docs/calibration/posterior-l0.md
bash tools/sbc-verdict.sh docs/calibration/sbc-a2-2d.md   # the gate reads this line

# The row above is the reference #108's width criterion is stated against, so it
# is re-measured weekly rather than trusted. The job reads the report's machine
# line and opens an issue when a gate moves; the recorded line is what it
# compares with.
bash tools/posterior-verdict.sh docs/calibration/posterior-l0.md
bash tools/width-verdict.sh docs/calibration/posterior-l0.md   # the sampled map's row
bash tools/posterior-compare.sh docs/calibration/posterior-recorded.txt \
    l0 3 true true true true

# The same bootstrap with the exact Huber curvature instead of the majoriser the
# card uses. `--prior` defaults to the card's map, so a run that omits it is
# describing the product; this one exists to say whether the curvature is what
# makes the bars too narrow.
cargo run -p umbra-cli --release -- bootstrap --engine a2 --prior exact \
    --datasets 40 --replicates 60 --seed 7 \
    --report docs/calibration/bootstrap-a2-2d-exact-prior.md

# The scheduled job's size: 10^4 draws as four shards of 2500, because one job
# at 1.7 s/draw outlives a runner. Each shard's verdict is compared with the
# recorded line before anything is opened.
bash tools/sbc-compare.sh docs/calibration/sbc-recorded.txt FAIL 2500 a2
```

### The default scene and its golden dataset

The shared scene lives in `web/src/scenes/default.json` in the format spec §8.1
fixes, and every solver reconstructs the same data derived from it. The loader
is `umbra_forward::scene::SceneSpec`, and it is strict on purpose: unknown keys
are rejected, unit strings are checked, and geometry that lies outside the voxel
grid fails to load rather than being silently invisible to the forward model.

The golden dataset in `crates/umbra-recon/tests/golden/default.json` records the
density field, `λ`, the sampled counts and a SHA-256 of those counts. It is
loaded by `crates/umbra-recon/tests/common` and pinned in two places:

```bash
cargo run -p umbra-cli -- golden            # rewrite it after an intended change
cargo test -p umbra-cli golden              # fails when the committed copy is stale
```

`cargo test -p umbra-recon` additionally re-derives `λ` and the counts from the
committed scene, so a physics change that moves any count cannot pass without the
golden being regenerated and reviewed. A diff in the golden is a change to every
reconstruction in the app: review it as physics, not as fixture churn.

### Oracle fixtures

The forward model's parity fixtures (spec §6.3) are generated by the independent
Python oracle in `tools/oracle/umbra_oracle` and committed to
`crates/umbra-forward/tests/fixtures/oracle/`. CI does not need Python: the
parity test reads the committed files, and a missing fixture fails it rather
than skipping.

```bash
cd tools/oracle
python -m umbra_oracle fixtures --out ../../crates/umbra-forward/tests/fixtures/oracle --seed 7
```

`python` is the repository `.venv`; its pins are in `tools/oracle/requirements.txt`.
The generator runs a self-test and refuses to write a fixture whose analytic
chord and voxel-field integral disagree beyond the tolerance that case declares,
so a wrong shape predicate fails generation instead of being committed. A diff
in these files after regeneration is a geometry change: review it as physics, not
as formatting.

The table format is fixed by spec §14.3 and carries a SHA-256 trailer; `gen-flux`
prints the digest it wrote, and the manifest records it. If you change any
physics constant, expect the digest to change — and say so in the PR, because
that changes every count in the app.

### Verifying the table against the reference quadrature

The flux parametrisation is checked against an independent `scipy` quadrature,
which lives outside the Rust build so it cannot share its mistakes:

```bash
python -m venv .venv
.venv/Scripts/pip install numpy scipy      # .venv/bin/pip on Linux/macOS
.venv/Scripts/python tools/oracle/check_flux.py
```

The script reimplements Guan et al. (2015) Eq. 3 independently, integrates it
with `scipy.integrate.quad`, and compares against the committed asset. At the
time of writing they agree to 0.08%, and both reproduce the ≈70 m⁻² s⁻¹ sr⁻¹
vertical intensity above 1 GeV. If the comparison ever fails, the table is wrong
or the citation is wrong — both are worth stopping for.

## Troubleshooting

- **`cargo: command not found`** — install the toolchain from rustup; nothing in
  this repo vendors a compiler.
- **`wasm-bindgen` version mismatch** — the CLI must match the `wasm-bindgen`
  crate version; reinstall with the version from `Cargo.lock`.
- **`make: command not found` on Windows** — install GNU Make with
  `choco install make` (or `winget install ezwinports.make`), then reopen Git
  Bash.
- **`no Chrome found` from `make web-browser`** — set `CHROME_PATH` to the
  Chrome or Chromium executable, for example
  `CHROME_PATH="/c/Program Files/Google/Chrome/Application/chrome.exe" make web-browser`.
- **Blank page on GitHub Pages** — the build must use the `/project-umbra/` base
  path. Cloudflare Pages deployments set `UMBRA_BASE=/`.
