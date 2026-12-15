/**
 * The A7 corner plot, drawn.
 *
 * A full matrix of the ellipse posterior's varying parameters: marginal
 * histograms on the diagonal and pairwise scatter plots below it. Everything is
 * the chain the `MCMC` task transferred; the statistics stay on the full chain
 * and only the drawing is thinned (`corner.ts`). An empty or constant chain
 * draws nothing rather than a grid of degenerate panels.
 */

import {
  cornerVariables,
  histogram,
  scatterPoints,
} from './corner.ts';

export interface CornerPlotProps {
  /** Post-burn-in draws, nine floats each: centre, semi-axes, angles. */
  samples: Float32Array | null;
  /** False means the sampler refused to summarise the chain. */
  converged: boolean;
}

const PANEL = 104;
const GAP = 12;
const LEFT = 58;
const TOP = 10;
const BOTTOM = 40;
const BINS = 20;
const SCATTER_LIMIT = 300;

export function CornerPlot({ samples, converged }: CornerPlotProps) {
  if (!samples || samples.length === 0) return null;
  if (!converged) {
    return (
      <p className="detail" data-testid="corner-plot-refused">
        The chain did not meet its split-R̂ gate, so no corner plot is drawn from it.
      </p>
    );
  }
  const variables = cornerVariables(samples);
  const n = variables.length;
  if (n === 0) return null;
  const rows = Math.floor(samples.length / 9);
  const width = LEFT + n * PANEL + (n - 1) * GAP + 12;
  const height = TOP + n * PANEL + (n - 1) * GAP + BOTTOM;
  const panelX = (col: number) => LEFT + col * (PANEL + GAP);
  const panelY = (row: number) => TOP + row * (PANEL + GAP);
  let circles = 0;
  let binsDrawn = 0;
  for (let row = 0; row < n; row += 1) {
    for (let col = 0; col < n; col += 1) {
      if (row > col) {
        circles += Math.min(
          variables[col]!.values.length,
          variables[row]!.values.length,
          SCATTER_LIMIT,
        );
      }
      if (row === col) binsDrawn += histogram(variables[col]!.values, BINS).length;
    }
  }

  return (
    <figure className="corner-figure">
      <svg
        data-testid="corner-plot"
        role="img"
        data-variables={n}
        data-samples={rows}
        data-circles={circles}
        data-bins={binsDrawn}
        viewBox={`0 0 ${width} ${height}`}
        width="100%"
        style={{ maxWidth: `${width}px` }}
        aria-label={`Corner plot of ${n} A7 ellipse posterior parameters over ${rows} draws: ${variables
          .map((variable) => variable.label)
          .join(', ')}. The diagonal panels are marginal histograms and the lower panels are pairwise scatter plots.`}
      >
        {variables.map((yVariable, row) =>
          variables.map((xVariable, col) => {
            const x = panelX(col);
            const y = panelY(row);
            if (row > col) {
              const points = scatterPoints(xVariable.values, yVariable.values, SCATTER_LIMIT);
              const xSpan = xVariable.max - xVariable.min || 1;
              const ySpan = yVariable.max - yVariable.min || 1;
              return (
                <g key={`${row}-${col}`} className="corner-pair">
                  <rect className="corner-panel" x={x} y={y} width={PANEL} height={PANEL} />
                  {points.map((point, index) => (
                    <circle
                      key={index}
                      className="corner-dot"
                      cx={x + ((point.x - xVariable.min) / xSpan) * PANEL}
                      cy={y + PANEL - ((point.y - yVariable.min) / ySpan) * PANEL}
                      r={1.1}
                    />
                  ))}
                </g>
              );
            }
            if (row === col) {
              const bins = histogram(xVariable.values, BINS);
              const peak = Math.max(1, ...bins.map((bin) => bin.count));
              const binWidth = PANEL / Math.max(1, bins.length);
              return (
                <g key={`${row}-${col}`} className="corner-hist">
                  <rect className="corner-panel" x={x} y={y} width={PANEL} height={PANEL} />
                  {bins.map((bin, index) => {
                    const barHeight = (bin.count / peak) * (PANEL - 4);
                    return (
                      <rect
                        key={index}
                        className="corner-bar"
                        x={x + index * binWidth}
                        y={y + PANEL - barHeight}
                        width={Math.max(1, binWidth - 0.8)}
                        height={barHeight}
                      />
                    );
                  })}
                </g>
              );
            }
            return (
              <rect
                key={`${row}-${col}`}
                className="corner-blank"
                x={x}
                y={y}
                width={PANEL}
                height={PANEL}
              />
            );
          }),
        )}
        {variables.map((variable, row) => (
          <text
            key={`label-${variable.index}`}
            className="corner-label"
            x={LEFT - 8}
            y={panelY(row) + PANEL / 2}
            textAnchor="end"
            dominantBaseline="middle"
          >
            {variable.label}
          </text>
        ))}
        {variables.map((variable, col) => (
          <text
            key={`tick-${variable.index}`}
            className="corner-label"
            x={panelX(col) + PANEL / 2}
            y={height - 14}
            textAnchor="middle"
          >
            {variable.min.toFixed(2)} … {variable.max.toFixed(2)}
          </text>
        ))}
      </svg>
      <figcaption>
        A7&rsquo;s ellipse posterior over {rows} draws,{' '}
        {variables.map((variable) => variable.label).join(', ')}. Diagonal panels
        are marginal histograms; lower panels are pairwise samples, thinned for the
        drawing while the intervals stay on the full chain.
      </figcaption>
    </figure>
  );
}
