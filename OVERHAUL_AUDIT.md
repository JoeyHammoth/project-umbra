# Overhaul audit: site and repository documentation

What was found, what was chosen, and what was deliberately not done. The work
follows `.agents/docs/SITE_STYLE_GUIDE.md`: sections 1–17 for the site, section 19
for the README, wiki and developer docs.

## 1. Inventory, before the change

| Surface | Where | State found |
|---|---|---|
| Published site | GitHub Pages, `web/dist` built by `.github/workflows/deploy.yml` | The instrument itself: one React page, dark only, no site metadata, no 404, no theme switch |
| Landing copy | `web/src/App.tsx` header | Title, one paragraph, no onward links |
| README | `README.md` | Accurate and dense: badges as bare shields links, no banner, no quick start, no diagram, documentation map present |
| Wiki | `JoeyHammoth/project-umbra.wiki`, 10 pages | Duplicated the docs folder; status text still said "scaffold" and "ticket #10" long after the work landed |
| `docs/` | `docs/*.md`, `docs/adr`, `docs/calibration`, `docs/assets` | Canonical and current; not duplicated anywhere after this change |
| Community files | `CONTRIBUTING.md`, `SECURITY.md`, `SUPPORT.md`, `CODE_OF_CONDUCT.md`, issue templates, PR template | Complete and project-specific |
| Agent instructions | none at the root | Missing |
| Banner, diagrams, social preview | none | Missing |

## 2. What was verified (phase D1)

| Claim | Check | Result |
|---|---|---|
| `cd web && npm test` | run in this tree | passes |
| `cd web && npm run typecheck` | run in this tree | passes |
| `cd web && npm run build` | run in this tree | passes |
| `cd web && npm run check:budget` | run after the build | passes, both budgets |
| `cd web && npm run check:browser` | run against the built bundle in headless Chrome | passes |
| `cargo test --workspace` | run in this tree | see the pull request; the run is recorded there |
| Banner text contrast | asserted by `tools/make-banner.mjs` for both schemes | passes (fg, muted, both accents) |
| Badge routes | shields.io `github/actions/workflow/status`, `github/v/tag`, `github/license`, static `docs` badge | not opened in a browser; the CI route is the one GitHub documents |

Everything else in the old README was kept because it was already specific and
checkable: campaign sizes, the calibration gates, the approximation list and the
references. Nothing was invented, and no benchmark number was added.

## 3. URL map

No page moved. Every wiki page keeps its name, so an inbound link still resolves;
the pages that used to duplicate the docs now summarise them and link to the
canonical file.

| Old | New | Note |
|---|---|---|
| Wiki `Home` | `docs/wiki/Home.md` | rewritten as the wiki's map, not a copy of the README |
| Wiki `Architecture`, `Physics-Model`, `Algorithm-Portfolio`, `Roadmap`, `Development-Setup`, `Contributing`, `Decision-Log` | same names in `docs/wiki/` | summary + canonical link; statuses corrected |
| Wiki `Glossary` | `docs/wiki/Glossary.md` | keeps the working terms, points at `GLOSSARY.md` for the full list |
| — | `docs/wiki/FAQ.md`, `Troubleshooting.md`, `Recipes-and-Examples.md` | new: the community surface the wiki is for |
| — | `web/public/404.html` | new page; registered in spec §8.4 because the licensing gate requires it |

## 4. Theme manifest

The site has no Astro project to hold a `site.config.ts`, so the manifest is
`web/src/theme.ts` — typed, imported by the app, and mirrored in
`web/src/tokens.css`.

| Field | Value | Why |
|---|---|---|
| Preset | `aurora` | An instrument read on a dark bench; elevation through lightness, glow only on the hero |
| Modifiers | `soft-glow`, `grain`, `grid-lines` | The glow behind the masthead is the bench light, the grain stops a flat gradient reading as plastic, and the faint measuring grid is the bench surface; no glass, no bento |
| Hue / hue 2 | 85 (amber) / 215 (blue) | The colours the app already used: amber for the instrument, blue for a quoted measurement |
| Default theme | dark | The canvas ramps in `ramp.ts` are drawn for black |
| Fonts | system sans and mono | No webfont is fetched: the payload budget is a success criterion of the spec, and the platform UI face is metrically fine for a tool |
| Motion | minimal | The instrument is the motion; reveals and parallax would sit behind numbers |
| Stage | `diagram3d` — the rain view | It is the project's own signature: real tracks, one draw call |

## 5. Deviations from the guide, and why

1. **No Astro/Starlight migration.** The published site *is* the product: a
   WebAssembly instrument that renders fields at 32 × 32 voxels and drives workers.
   Astro would add a docs shell this project does not yet have pages for, and
   re-scaffolding the app would risk the physics for a documentation improvement.
   The guide permits keeping the framework with a written reason (section 2.1);
   this is it. The tokens, presets, motion rules and accessibility checks were
   applied on top instead.
2. **The instrument stays dark in both themes.** Density, `Z` and σ are drawn
   against black, like an oscilloscope trace, and their ramps start at near-black
   on purpose. The light theme changes the shell, not the data.
3. **No OG image.** `og:image` would need an absolute URL to a committed PNG, and
   every file under `web/public/` needs a spec §8.4 row. The social preview lives
   in `.github/assets/` and is uploaded by hand instead; the link preview carries
   text only.
4. **No markdownlint or link-check CI job.** The decision for the link check is
   recorded in [ADR 0004](docs/adr/0004-docs-link-check.md): gate relative links
   on pull requests, resolve wiki page names through the `X` → `X.md` rewrite,
   and keep external URLs on a weekly schedule. The check itself is issue #103
   and is left there rather than folded into this change. Markdownlint stays a
   separate warning-level question.
5. **No wiki-sync workflow.** Whether the default `GITHUB_TOKEN` may push to a
   wiki is not something this repository can test before merging, and a job that
   fails on every push to `main` is worse than no job. `tools/sync-wiki.sh` does
   the same copy with a token the maintainer supplies, and can be run and checked
   today.

## 6. Visual pass after the audit

The shell was restyled against the same guide after the audit was written. No
content, fact or URL changed.

- **Hero.** The masthead now has a decorative SVG figure (`web/src/MuonFigure.tsx`)
  of the default scene: pyramid cross-section, hidden chamber and corridor, the
  detector trench, the fan of directions, and ten muon tracks. It is `aria-hidden`,
  has no baked text, and uses token colours only. The tracks are CSS streaks that
  stop under `prefers-reduced-motion`; in that mode each track is drawn in full,
  so the static frame still shows the flux crossing the rock and the void.
- **Proof strip.** Three facts already true in the repo — Rust to WebAssembly, ten
  stages over one protocol, no backend.
- **Motifs.** Three in total: `soft-glow` (two lamp radials behind the masthead),
  `grain`, and `grid-lines` (the bench grid behind the page).
- **Readouts.** The pipeline is a dotted timeline, the long build status is set as
  a monospace instrument readout, and a scroll-progress rule uses
  `animation-timeline: scroll()` so it costs no script.
- **Faults the screenshots caught, now fixed.** (1) The masthead glow was clipped
  into a hard-edged filled rectangle; the radials now go transparent before the
  box edge. (2) The proof strip wrapped badly inside the hero column; it moved to
  a full-width row under the grid. (3) Under reduced motion every track stopped as
  a short dash above the pyramid; the static frame now draws full tracks.
- **Checked by eye.** Desktop at 1440 px in dark and light; phone width at 390 px
  in dark and light with true device emulation (390 px viewport, 390 px scroll
  width, so no sideways scroll); the reduced-motion frame in both themes.
- **Still unverified.** The painted density, scan and rain panels were blank in the
  screenshots because Chrome's virtual-time budget outruns the workers; only the
  browser gate proves them. The reduced-motion and phone views were checked as
  still frames, not as interactions.

## 7. Not done, and known gaps

- `TODO(content)`: there is no coverage badge, because there is no coverage
  upload. There is no release badge, only a tag badge, because no GitHub Release
  exists yet.
- `TODO(verify)`: the shields.io routes were not opened in a browser.
- The new light theme was checked by build, typecheck and the browser gate, not by
  eye on a real screen. The canvas panels are unchanged by design; the shell is
  the part to look at.
- Mobile 60 fps for the 3-D track view remains open (#23): the harness measures a
  software rasteriser.
- A structured `CITATION.cff` is not present; the project has references but no
  authored release to cite.
