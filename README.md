<!-- BANNER:START -->
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/banner-dark.svg">
    <img alt="UMBRA: an interactive muon-tomography observatory" src=".github/assets/banner-light.svg" width="100%">
  </picture>
</p>
<!-- BANNER:END -->

# UMBRA

Cosmic-ray muons image the inside of large structures. Stone absorbs them far
more than air, so a hidden chamber shows up as an excess of muons from a
particular direction — that is how the ScanPyramids team found the Big Void in
2017. UMBRA turns that into an instrument you can drive in a browser: build a
pyramid, hide a chamber, place detectors, watch muons rain down, reconstruct the
density, and then do the statistics properly — is the void real, how confident
are we, and where should the next detector go?

Everything runs client-side. Static hosting, no accounts, no backend, £0/month.

<!-- BADGES:START -->
[![CI status](https://img.shields.io/github/actions/workflow/status/JoeyHammoth/project-umbra/ci.yml?branch=main&style=flat-square&labelColor=08090d&label=CI)](https://github.com/JoeyHammoth/project-umbra/actions/workflows/ci.yml)
[![Latest tag](https://img.shields.io/github/v/tag/JoeyHammoth/project-umbra?style=flat-square&labelColor=08090d&label=tag)](https://github.com/JoeyHammoth/project-umbra/tags)
[![Licence: MIT](https://img.shields.io/github/license/JoeyHammoth/project-umbra?style=flat-square&labelColor=08090d)](LICENSE)
[![Documentation](https://img.shields.io/badge/docs-online-1f6f8b?style=flat-square&labelColor=08090d)](docs)
<!-- BADGES:END -->

[Open the observatory](https://joeyhammoth.github.io/project-umbra/) · [Documentation](docs) · [Wiki](https://github.com/JoeyHammoth/project-umbra/wiki) · [Discussions](https://github.com/JoeyHammoth/project-umbra/discussions)

![UMBRA showing an orange reconstructed density map and a blue Z-score scan for the default scene](docs/assets/lab-default-scene.png)

The default scene pairs the reconstructed density (left) with the scan for local density deficits (right).

## Status

> [!NOTE]
> **Early, but it runs end to end.** A 2-D scene is traversed into a CSR
> path-length operator, counts are simulated from it, A1 and A2 reconstruct them,
> and the A6 scan reports a global significance calibrated against a 3×10⁵-toy
> campaign on the plane and a 10⁶-toy campaign on a volume, both passing
> ([docs/ROADMAP.md](docs/ROADMAP.md)). A8/A11 close out M3; inference,
> experiment design and the observatory (M4–M6) are still open.

## Why UMBRA

- **The problem.** Muon tomography is usually taught as a picture — muons pass
  through, dense rock blocks them — and the picture hides the three parts that
  decide whether a result means anything: the inverse problem is limited-angle,
  the statistics are a look-elsewhere effect over millions of candidate voids,
  and the next detector placement decides whether the answer was ever reachable.
  UMBRA makes each of those something you can turn a dial on and watch.
- **Who it is for.** Physicists and engineers learning muography, and anyone who
  wants to see why an uncorrected 3σ local excess is not a discovery.
- **How it differs.** Geant4, and the muography codes built on it, is the right
  tool for simulating a real detector at the particle level; it is not built to
  run in a tab or to explain a significance to you. Published monument analyses
  are bespoke pipelines fitted to one structure. UMBRA is deliberately a
  validated approximation with documented error — the approximations are listed
  in [docs/PHYSICS.md](docs/PHYSICS.md) — and the error is shown on screen rather
  than left in a paper.

## What it does

| | |
|---|---|
| **Forward model** | A scene becomes a sparse path-length operator; muon flux, energy loss and the detector model turn it into expected counts at any exposure |
| **Reconstruction** | A1–A5 solvers on the same data: transmission EM, Poisson MAP with one-sided sparsity, PDHG, plug-and-play |
| **Detection** | A6 profile-likelihood scan, Asimov sensitivity, and a look-elsewhere correction against background-only toys |
| **Inference** | A7 posterior on a void, with convergence diagnostics stated rather than assumed |
| **Design** | A9 utility maps and greedy detector placement: where the next detector buys the most information |
| **Visibility** | A10 Fisher sensitivity, local PSF and null-space modes: what the geometry can never show you |

## Quick start

Prerequisites: stable Rust with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` matching `Cargo.lock`, Node.js 20.19+ or 22.12+, GNU Make, and Chrome or Chromium for the browser gate (see [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)).

```bash
git clone https://github.com/JoeyHammoth/project-umbra.git
cd project-umbra
make setup
make check
cd web && npm run dev
```

Open <http://localhost:5173/project-umbra/>. The page assembles the default scene
on load and prints its own result: rays × voxels, non-zero path lengths, the
events drawn, the reconstructed field and the scan's peak.

## How it works

```mermaid
flowchart LR
  scene[Scene spec] --> build[BUILD_SYSTEM: CSR path lengths]
  build --> expected[EXPECTED: lambda from density]
  expected --> sim[SIMULATE: Poisson counts]
  sim --> recon[RECON: A1-A5]
  sim --> scan[SCAN + LEE: is it real?]
  sim --> mcmc[MCMC: what is it?]
  build --> design[DESIGN: where next?]
  build --> psf[PSF: what can never be seen?]
```

Each stage is a task with a content key, so a changed input invalidates only its
descendants; results are cached in IndexedDB and a URL reproduces its universe.
The Rust core compiles to WebAssembly and stays on the worker side; arrays cross
the boundary as transferred `Float32Array`/`Uint32Array` buffers, never as JSON.
Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the layers, the crate rule
and the budgets.

## Documentation

| Document | Contents |
|---|---|
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Layers, crates, task graph, Rust ↔ TypeScript contract, invariants |
| [docs/PHYSICS.md](docs/PHYSICS.md) | Forward model, constants, fidelity levels, documented approximations |
| [docs/ALGORITHMS.md](docs/ALGORITHMS.md) | The A1–A13 portfolio, what each buys, current status |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Milestones M0–M6 with exit criteria |
| [docs/calibration](docs/calibration) | Calibration verdicts and recorded reports (LEE, SBC, bootstrap, posterior) |
| [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) | Local setup, commands, CI, offline tooling |
| [docs/adr](docs/adr) | Architecture decision records |
| [GLOSSARY.md](GLOSSARY.md) | Domain vocabulary used in code, issues and docs |
| [source/UMBRA_DESIGN_SPEC.md](source/UMBRA_DESIGN_SPEC.md) | The design specification: equations, portfolio, tooling, risks, appendices |
| [Wiki](https://github.com/JoeyHammoth/project-umbra/wiki) | FAQ, troubleshooting and worked examples for readers |

The design spec is v0.2 and complete through §14. The original CT lab that seeded
the ray-integral picture is preserved unmodified in [source/ctlab](source/ctlab).

## Compatibility

| Component | Supported |
|---|---|
| Rust | stable, pinned by `rust-toolchain.toml`; CI uses 1.100.0 |
| Node.js | 20.19+ or 22.12+ (Vite 8's floor); CI uses 22 |
| Browser | any with WebAssembly and module workers; WebGL2 adds the 3-D track view, and the 2-D view is the fallback |

## Contributing

Contributions are welcome, including docs fixes and a failing test for a bug you
found. See [CONTRIBUTING.md](CONTRIBUTING.md); the short version is one ticket
per branch, a conventional commit subject, and PRs that state acceptance
criteria and evidence. Run the gates before you push:

```bash
make check
```

The [`Makefile`](Makefile) is the authoritative gate list; CI calls the same
targets. See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for prerequisites and
narrower targets.

New here? Look for [`good first issue`](https://github.com/JoeyHammoth/project-umbra/issues?q=is%3Aopen+label%3A%22good+first+issue%22)
for something sized to an evening, or [`help wanted`](https://github.com/JoeyHammoth/project-umbra/issues?q=is%3Aopen+label%3A%22help+wanted%22)
for work that needs a hand. Comment on the issue and it is yours.

## Support

| I want to… | Go here |
|---|---|
| Ask a question or float an idea | [Discussions](https://github.com/JoeyHammoth/project-umbra/discussions) |
| Report a bug or request work | [Issues](https://github.com/JoeyHammoth/project-umbra/issues/new/choose) |
| Report a vulnerability | [SECURITY.md](SECURITY.md) — privately, never in an issue |

More in [SUPPORT.md](SUPPORT.md).

## Scientific honesty

UMBRA is not a predictor of chambers in real monuments, and not a Geant4-class
transport code. It is a validated approximation with documented error. Every
scenario is schematic and labelled as such; every reconstruction is shown with an
indication of how much to believe it.

## Licence

MIT — see [LICENSE](LICENSE). Third-party material vendored into the tree is
listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md); the only entry today
is the Random123 known-answer vector file used as RNG test data, which stays
under its own BSD-3-Clause terms.

## References

- Gaisser, *Cosmic Rays and Particle Physics*; Guan et al. (2015) for the
  large-angle flux correction.
- Groom, Mokhov & Striganov (2001), muon stopping-power and range tables.
- Morishima et al. (2017), the ScanPyramids Big Void; Procureur et al. (2023),
  the North Face Corridor.
- Lange & Carson (1984); Erdoğan & Fessler (1999); Chambolle & Pock (2011);
  Beck & Teboulle (2009); Cowan et al. (2011); Gross & Vitells (2010);
  Goodman & Weare (2010); Skilling (2006); Wald (1945); Nemhauser et al. (1978);
  Talts et al. (2018).
