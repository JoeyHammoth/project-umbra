/**
 * A7's ellipse posterior card.
 *
 * Shared by the instrument view and the Characterise view so the two cannot
 * report the fit differently. Every number is read from the `MCMC` result: the
 * convergence gate decides whether an interval is printed at all, and the Bayes
 * factor carries its own warning because it answers a different question from
 * the scan's `Z`.
 */

export interface McmcSummary {
  /** `[min, max]` per centre coordinate, flattened. */
  centre: Float32Array;
  /** `[min, max]` per semi-axis, flattened. */
  semi: Float32Array;
  rHat: number;
  tau: number;
  acceptance: number;
  converged: boolean;
  samples: number;
  logBayesFactor: number | null;
  ms: number;
}

/** Median and 16–84th percentile of a flattened `[min, max, …]` interval. */
function flattenedInterval(flat: Float32Array, axis: number): string {
  const low = flat[axis * 2] ?? Number.NaN;
  const high = flat[axis * 2 + 1] ?? Number.NaN;
  return `${((low + high) / 2).toFixed(2)} [${low.toFixed(2)}, ${high.toFixed(2)}]`;
}

export function McmcCard({ mcmc }: { mcmc: McmcSummary }) {
  return (
    <p
      className="detail"
      data-testid="mcmc"
      data-r-hat={mcmc.rHat}
      data-converged={mcmc.converged}
      data-ms={mcmc.ms}
    >
      {mcmc.converged
        ? `A7 fits one axis-aligned ellipse to the same counts: centre x = ${flattenedInterval(mcmc.centre, 0)} m, y = ${flattenedInterval(mcmc.centre, 1)} m; semi-axes ${flattenedInterval(mcmc.semi, 0)} m and ${flattenedInterval(mcmc.semi, 1)} m (16–84th percentile, ${mcmc.samples} samples). Split-R̂ = ${mcmc.rHat.toFixed(2)}, τ = ${mcmc.tau.toFixed(1)}, acceptance ${(mcmc.acceptance * 100).toFixed(0)}%. The scene's void is a capsule, so this ellipse is an approximation rather than a reparameterisation; the out-of-plane parameters are fixed, because the built operator is a 2-D slice.`
        : `A7's chain did not converge (split-R̂ = ${mcmc.rHat.toFixed(2)}), so it reports no posterior rather than a wide interval from a chain that has not mixed.`}{' '}
      {mcmc.logBayesFactor === null
        ? 'The no-void model is degenerate here, so no Bayes factor is quoted.'
        : `ln BF against no void = ${mcmc.logBayesFactor.toFixed(1)}. A Bayes factor compares the two models' predictive performance; it answers a different question from the scan's Z, and the two can disagree without either being wrong.`}{' '}
      The posterior and its nested evidence took {Math.round(mcmc.ms)} ms here, round trip.
    </p>
  );
}
