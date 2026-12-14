<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/JoeyHammoth/project-umbra/main/.github/assets/banner-dark.svg">
    <img alt="UMBRA: an interactive muon-tomography observatory" src="https://raw.githubusercontent.com/JoeyHammoth/project-umbra/main/.github/assets/banner-light.svg" width="100%">
  </picture>
</p>

# UMBRA wiki

This wiki is the community notice-board for **UMBRA**, an interactive
muon-tomography observatory that runs entirely in your browser. It answers the
questions a reader has while using the app, and points at the canonical documents
for everything else.

- **The instrument:** <https://joeyhammoth.github.io/project-umbra/>
- **Canonical documentation:** [docs/](https://github.com/JoeyHammoth/project-umbra/tree/main/docs) in the repository
- **Source and issues:** [project-umbra](https://github.com/JoeyHammoth/project-umbra)

The pages here are edited in the repository under `docs/wiki/` and published by a
workflow, so a change to the wiki is reviewable in a pull request.

## Start here

| Page | What you get |
|---|---|
| [FAQ](FAQ) | The questions the app raises: is the void real, why the bars, why so blocky |
| [Troubleshooting](Troubleshooting) | A blank page, a stale cache, a wasm mismatch |
| [Recipes and Examples](Recipes-and-Examples) | Short, checked things to do with the instrument |
| [Glossary](Glossary) | The vocabulary the app, the docs and the issues share |
| [Architecture](Architecture) | The layers and the crate rule, in one screen |
| [Physics Model](Physics-Model) | The chain from density to counts, and what is approximated |
| [Algorithm Portfolio](Algorithm-Portfolio) | A1–A13 and what each one buys |
| [Roadmap](Roadmap) | Milestones and what is still open |
| [Development Setup](Development-Setup) | Toolchains and commands |
| [Contributing](Contributing) | Branch, commit and PR conventions |
| [Decision Log](Decision-Log) | The ADRs, and why the rejected options were rejected |

## What it is, in one paragraph

A detector counts muons per direction. A muon survives a path only if its energy
exceeds the minimum needed for the opacity it crosses, `X = ∫ρ dl`. A cavity
lowers `X`, lowers that threshold, and raises the count. So the measurement is a
ratio of void length to total path length — which is why small cavities are
effectively invisible, why exposure is measured in weeks, and why the
interesting question is always "is this excess real?" rather than "what does the
picture look like?".

## Status

Early, but it runs end to end. The forward model, reconstruction (A1–A5), the
scan with its look-elsewhere calibration (A6), the sequential test (A8) and the
uncertainty machinery (A11) are in the shipped app; inference (A7), design (A9)
and the visibility tools (A10) are partly landed and partly open. Read
[Roadmap](Roadmap) for the current line, or
[docs/ROADMAP.md](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/ROADMAP.md)
for the detail.

## Sources

The design specification is
[`source/UMBRA_DESIGN_SPEC.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/source/UMBRA_DESIGN_SPEC.md)
(v0.2, complete through §14). The original CT lab that seeded the ray-integral
picture is preserved in
[`source/ctlab`](https://github.com/JoeyHammoth/project-umbra/tree/main/source/ctlab).
