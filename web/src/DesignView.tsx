/**
 * The Design view: A9's Asimov utility map and the greedy next-detector order.
 *
 * The candidates are the bottom-edge ring `umbra_design::edge_candidates`
 * derives from the scene's own grid, so the drawing cannot disagree with the
 * task about where a candidate sits. Each bar is the utility of that candidate
 * placed alone; the number over it is its position in the greedy placement
 * order. The reader can change the candidate count and the saturation scale
 * `kappa`, and the task re-runs on the new content key.
 */

export interface DesignOutcomeState {
  /** Asimov utility of each candidate placed alone, in candidate order. */
  utility: Float32Array;
  /** All candidate indices, in greedy placement order. */
  greedyOrder: number[];
  candidates: number;
  kappa: number;
  ms: number;
}

export interface DesignViewProps {
  result: DesignOutcomeState | null;
  candidates: number;
  kappa: number;
  onCandidates: (count: number) => void;
  onKappa: (kappa: number) => void;
  error: string | null;
}

export const CANDIDATE_CHOICES = [8, 12, 16, 24, 32] as const;
export const KAPPA_CHOICES = [
  { label: '1e4', value: 1e4 },
  { label: '1e5', value: 1e5 },
  { label: '1e6', value: 1e6 },
] as const;

const WIDTH = 600;
const HEIGHT = 180;
const LEFT = 40;
const RIGHT = 580;
const TOP = 28;
const BOTTOM = 150;

export function DesignView({
  result,
  candidates,
  kappa,
  onCandidates,
  onKappa,
  error,
}: DesignViewProps) {
  const n = result?.candidates ?? candidates;
  const values = result ? Array.from(result.utility) : [];
  const max = values.length > 0 ? Math.max(...values) : 0;
  const rank = new Map<number, number>();
  result?.greedyOrder.forEach((index, order) => rank.set(index, order + 1));
  const x = (index: number) => LEFT + ((index + 0.5) / Math.max(1, n)) * (RIGHT - LEFT);
  const heightOf = (value: number) =>
    max > 0 ? ((BOTTOM - TOP) * Math.max(0, value)) / max : 0;
  const best = values.reduce(
    (top, value, index) => (value > (values[top] ?? -Infinity) ? index : top),
    0,
  );
  const order = result?.greedyOrder.join(',') ?? '';

  return (
    <section aria-labelledby="design">
      <h2 id="design">Design</h2>
      <div className="design-controls">
        <label className="design-control">
          <span>Candidates</span>
          <select
            data-testid="design-candidates"
            value={candidates}
            onChange={(event) => onCandidates(Number(event.target.value))}
          >
            {CANDIDATE_CHOICES.map((count) => (
              <option key={count} value={count}>
                {count}
              </option>
            ))}
          </select>
        </label>
        <label className="design-control">
          <span>κ (utility scale)</span>
          <select
            data-testid="design-kappa"
            value={kappa}
            onChange={(event) => onKappa(Number(event.target.value))}
          >
            {KAPPA_CHOICES.map((choice) => (
              <option key={choice.value} value={choice.value}>
                {choice.label}
              </option>
            ))}
          </select>
        </label>
      </div>
      {error ? (
        <p className="detail" data-testid="design-error">
          DESIGN failed: {error}
        </p>
      ) : result ? (
        <figure className="design-figure">
          <svg
            data-testid="design-map"
            role="img"
            data-candidates={result.candidates}
            data-order={order}
            data-best={best}
            data-utility-sum={values.reduce((sum, value) => sum + value, 0).toFixed(6)}
            viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
            width="100%"
            aria-label={`Asimov utility of ${result.candidates} detector candidates along the bottom edge, utility scale kappa ${result.kappa}. Candidate ${best} has the largest single-placement utility; the greedy order starts at candidate ${result.greedyOrder[0] ?? 'none'}.`}
          >
            <line className="design-baseline" x1={LEFT} x2={RIGHT} y1={BOTTOM} y2={BOTTOM} />
            {values.map((value, index) => {
              const barHeight = heightOf(value);
              const placed = rank.get(index);
              return (
                <g key={index} className="design-candidate">
                  <rect
                    className="design-bar"
                    x={x(index) - Math.max(4, (RIGHT - LEFT) / n / 3)}
                    y={BOTTOM - barHeight}
                    width={Math.max(8, ((RIGHT - LEFT) / n) * 0.66)}
                    height={barHeight}
                  />
                  <text
                    className="design-rank"
                    x={x(index)}
                    y={BOTTOM - barHeight - 5}
                    textAnchor="middle"
                  >
                    {placed ?? ''}
                  </text>
                  <text
                    className="design-index"
                    x={x(index)}
                    y={BOTTOM + 14}
                    textAnchor="middle"
                  >
                    {index}
                  </text>
                </g>
              );
            })}
            <text x={LEFT} y={14}>
              utility
            </text>
            <text x={RIGHT} y={14} textAnchor="end">
              greedily placed rank
            </text>
            <text x={LEFT} y={HEIGHT - 8}>
              candidate along the bottom edge
            </text>
          </svg>
          <figcaption>
            Asimov utility of each of {result.candidates} candidates placed alone along the
            bottom edge, at κ = {result.kappa.toExponential(0)}. The number over each bar is
            its rank in the greedy order, which starts with candidate{' '}
            {result.greedyOrder[0] ?? 'none'}. Measured round trip:{' '}
            {Math.round(result.ms)} ms.
          </figcaption>
        </figure>
      ) : (
        <p className="detail" data-testid="design-status">
          Computing the utility map for {candidates} candidates…
        </p>
      )}
    </section>
  );
}
