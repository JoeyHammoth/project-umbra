# Recipes and Examples

Short things to do with the instrument, and what each one shows. The canonical
explanations are in the
[docs folder](https://github.com/JoeyHammoth/project-umbra/tree/main/docs).

## Share a view

Move the exposure or the detector and copy the address. Scene and exposure are
encoded in the URL hash, so the link reproduces the same universe for anyone who
opens it. That is also why a share link from an older build can open on a
different result: the cache is cleared per commit, and the numbers are recomputed
by the code you are running.

## Watch the exposure buy information

Drag the exposure from one hour towards a day. The operator and λ keep their
content keys, so only the counts, the density and the scan are recomputed. The
density sharpens and the σ map narrows; that is exposure buying information, not
the algorithm improving.

## Ask the look-elsewhere question properly

Set the toy count to its coarse end to see whether the peak is ordinary in
milliseconds, then to its fine end for a smaller Monte Carlo step. The measured
cost is printed beside the control, so the trade is visible rather than assumed.
A p-value at the floor of what the toy count can express is not a discovery — the
paragraph says so.

## Compare the Laplace bars with a real posterior

The bars beside the density are the local Gaussian approximation. Press "Sample
the exact posterior": one chain at the campaign's budget, about 12 s on a laptop.
The caption then quotes the chain's own diagnostics and the number of voxels that
never moved, which are given no bar at all.

## Find out what the geometry cannot see

Voxels that no ray crosses are painted black on the σ map rather than given a
wide interval: an interval there would be the prior's assertion, not a
measurement. Count them in the caption, then move the detector and watch the
black region change shape. That region is the missing wedge, and it is why
limited-angle reconstructions elongate.

## Refit the same data

"Refit 16 Poisson draws" redraws counts from the fit's own λ̂ and re-solves. The
empirical σ then disagrees with the Laplace map by a stated factor — the page
reports the ratio rather than printing the same numbers twice. The recorded
campaign is the coverage measurement; the button is a demonstration.

## Reproduce a recorded campaign

The campaign reports in
[`docs/calibration/`](https://github.com/JoeyHammoth/project-umbra/tree/main/docs/calibration)
carry machine-readable verdict lines, and each one has the command that produced
it in
[docs/DEVELOPMENT.md](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/DEVELOPMENT.md).
Copy the command, run it, and compare the new line with the recorded one; the CI
jobs do exactly that.
