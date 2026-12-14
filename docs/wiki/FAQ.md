# FAQ

The canonical answers live in the [docs folder](https://github.com/JoeyHammoth/project-umbra/tree/main/docs);
this page collects the questions the instrument itself raises.

## Is this a scan of a real pyramid?

No. Every scene is schematic and labelled as such. The geometry is modelled on
published descriptions and is never a prediction about a real monument. The
method is the subject; the pyramid is the familiar example.

## The scan found a 1.66σ peak. Is there a chamber?

No. The default scene's counts are drawn from the scene's own density, so the
honest answer is "no detection", and a peak of that size is ordinary noise. The
app says so in the caption rather than dressing the number up. A detection claim
needs the look-elsewhere correction as well: a local `Z` describes one position,
and the search covers every position.

## Why is the local significance not a global one?

Because the same data were tested at every candidate position and scale. The
probability that *some* position reaches 3σ is much larger than the probability
that *one named* position does. The look-elsewhere calibration answers the global
question by running the same search over background-only toys; its paragraph is
the one that quotes a global `p` with an interval.

## Why are the error bars only an approximation?

The bars beside the density are the Laplace map: the curvature of the likelihood
at the fit, which is a local Gaussian statement. The recorded campaign in
[`docs/calibration/posterior-l0.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/calibration/posterior-l0.md)
measures how far that is from an exact posterior, and the answer is: far enough
to matter. The "sample the exact posterior" button runs one chain at the
campaign's budget (about 12 s) so the two can be compared on screen.

## Why does it look blocky?

One voxel is one pixel, and the image is not smoothed. Smoothing would hide
exactly the single-voxel features a reconstruction is being looked at for. On the
32 × 32 default grid that means each square is a real 0.5 m voxel.

## Do I need a GPU?

No. The reconstruction, the statistics and the counts all run on the CPU in a Web
Worker. A WebGL2 context adds the 3-D track view of the muon sample; without one
the same sample is drawn as pixels.

## Can I share what I am looking at?

Yes — the address is the state. Scene and exposure are encoded in the URL hash,
so a copied link reproduces the same universe. A different build starts from an
empty cache on purpose: a result computed by code that is no longer shipped is
not a result about this page.

## Where do the numbers on the page come from?

From the worker, not from text in the app. The status line, the scan peak, the
calibration, the chain diagnostics and the tracks are all values that crossed the
worker boundary as typed arrays. The figures that describe a *campaign* rather
than this page — coverage, rates, thresholds — are recorded in
[`docs/calibration/`](https://github.com/JoeyHammoth/project-umbra/tree/main/docs/calibration)
and cited with their file.

## Something is wrong with the build. Where do I look?

[Troubleshooting](Troubleshooting) covers the blank page, the stale cache and the
`wasm-bindgen` version mismatch. If the app is fine but the physics is not, that
is an issue, and a failing test is the most useful kind of report.
