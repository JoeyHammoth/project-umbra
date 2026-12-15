/**
 * The Detect view: the scan and the look-elsewhere calibration read as one
 * claim.
 *
 * A local `Z` on its own is not a discovery claim, so this view puts the peak,
 * the global `p` from the same search and the extrapolated global-3σ threshold
 * in one line, with the curve they come from beside it. No number is recomputed
 * here: every value is the `SCAN`/`LEE_CALIB` result the worker transferred.
 */

import { GlobalPPlot } from './GlobalPPlot';

export interface DetectClaim {
  peakZ: number;
  globalPAtPeak: number;
  /** Half-width of the 95% Wilson interval on `globalPAtPeak`, when there is one. */
  intervalHalf: number | null;
  toysAtOrAbovePeak: number;
  toys: number;
  zAt3Sigma: number | null;
  toysAboveU0: number;
  meanEulerAtU0: number;
  eulerStderr: number;
  maxToyZ: number;
  curve: Float32Array | null;
  u0: number;
}

export function DetectView({ claim }: { claim: DetectClaim | null }) {
  if (!claim) {
    return (
      <section aria-labelledby="detect">
        <h2 id="detect">Detect</h2>
        <p className="detail">Waiting for the scan and its look-elsewhere calibration…</p>
      </section>
    );
  }
  const threshold =
    claim.zAt3Sigma === null
      ? 'no extrapolated global 3σ threshold yet'
      : `an extrapolated global 3σ threshold of ${claim.zAt3Sigma.toFixed(2)}σ`;
  return (
    <section aria-labelledby="detect">
      <h2 id="detect">Detect</h2>
      <p
        className="detail"
        data-testid="detect-claim"
        data-peak-z={claim.peakZ}
        data-global-p={claim.globalPAtPeak}
        data-z-3sigma={claim.zAt3Sigma ?? ''}
        data-toys={claim.toys}
      >
        The score scan's largest local peak is <strong>{claim.peakZ.toFixed(2)}σ</strong>.
        Over the same search, {claim.toysAtOrAbovePeak} of {claim.toys} background-only toys
        matched or beat it, so its global <em>p</em> is{' '}
        <strong>{claim.globalPAtPeak.toFixed(3)}</strong>
        {claim.intervalHalf === null ? '' : ` ± ${claim.intervalHalf.toFixed(3)} at 95%`}.
        {claim.zAt3Sigma === null
          ? ` No toy reached the ${claim.u0.toFixed(1)}σ Euler anchor, so there is no extrapolated global 3σ threshold.`
          : ` From the ${claim.toysAboveU0} toys above ${claim.u0.toFixed(1)}σ (mean χ = ${claim.meanEulerAtU0.toFixed(2)} ± ${claim.eulerStderr.toFixed(2)}), the same search reaches a global 3σ rate at ${claim.zAt3Sigma.toFixed(2)}σ.`}{' '}
        This is one claim: the local peak is {claim.peakZ.toFixed(2)}σ, the search-wide
        false-positive rate there is {claim.globalPAtPeak.toFixed(3)}, and {threshold}.
      </p>
      <GlobalPPlot
        curve={claim.curve}
        peakZ={claim.peakZ}
        toys={claim.toys}
        meanEuler={claim.meanEulerAtU0}
        meanEulerStderr={claim.eulerStderr}
        u0={claim.u0}
        maxToyZ={claim.maxToyZ}
      />
    </section>
  );
}
