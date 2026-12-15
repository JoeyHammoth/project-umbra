/**
 * The Posterior view: the field's sampled marginal and A7's ellipse chain.
 *
 * `POSTERIOR` returns three maps per voxel — the 15.87th percentile, the 84.13th
 * percentile and the marginal width — from the HMC chain on the same potential
 * A2 minimises. They are painted on the field's own grid with the uncertainty
 * ramp, beside the corner plot of the `MCMC` chain. A view that has no sampled
 * map yet says so and offers the same opt-in button rather than substituting the
 * Laplace bars, which are a different statement.
 */

import { useEffect, useRef } from 'react';

import { CornerPlot } from './CornerPlot';
import { paintSigma } from './DensityView';
import { WIDTH_LEGEND } from './ramp.ts';

export interface PosteriorMaps {
  sigma: Float32Array;
  lower: Float32Array;
  upper: Float32Array;
  frozen: number;
  samples: number;
  seconds: number;
  reused: boolean;
}

export interface PosteriorViewProps {
  /** Voxels per row of the field's grid. */
  grid: number;
  /** A7's raw chain, nine floats per draw. */
  chain: Float32Array | null;
  converged: boolean;
  maps: PosteriorMaps | null;
  onSample: () => void;
}

const PANELS = [
  { key: 'lower', label: '15.87th percentile', testid: 'posterior-lower' },
  { key: 'upper', label: '84.13th percentile', testid: 'posterior-upper' },
  { key: 'sigma', label: 'marginal σ', testid: 'posterior-sigma' },
] as const;

export function PosteriorView({
  grid,
  chain,
  converged,
  maps,
  onSample,
}: PosteriorViewProps) {
  const canvases = useRef<Record<string, HTMLCanvasElement | null>>({});

  useEffect(() => {
    if (!maps) return;
    for (const panel of PANELS) {
      const canvas = canvases.current[panel.testid];
      const field = maps[panel.key];
      if (!canvas || !field || field.length === 0) continue;
      const painted = paintSigma(field, grid);
      canvas.width = grid;
      canvas.height = painted.height;
      const context = canvas.getContext('2d');
      if (!context) continue;
      context.putImageData(new ImageData(painted.data, grid, painted.height), 0, 0);
    }
  }, [maps, grid]);

  return (
    <section aria-labelledby="posterior">
      <h2 id="posterior">Posterior</h2>
      {maps ? (
        <>
          <p
            className="detail"
            data-testid="posterior-maps"
            data-samples={maps.samples}
            data-frozen={maps.frozen}
            data-seconds={maps.seconds.toFixed(1)}
          >
            The field&rsquo;s sampled marginal from one HMC chain on A2&rsquo;s
            potential: {maps.samples} draws per voxel, {maps.seconds.toFixed(1)} s
            on this machine
            {maps.reused
              ? ' — kept from earlier in this session, so these counts do not pay for a second chain'
              : ''}
            {maps.frozen > 0
              ? `, with ${maps.frozen} voxels that never moved and are given no interval`
              : ''}
            . The three maps below are the 15.87th percentile, the 84.13th
            percentile and the marginal width per voxel on the scene&rsquo;s own grid.
          </p>
          <div className="posterior-maps">
            {PANELS.map((panel) => (
              <figure key={panel.key} className="density posterior-figure">
                <canvas
                  ref={(node) => {
                    canvases.current[panel.testid] = node;
                  }}
                  data-testid={panel.testid}
                  role="img"
                  aria-label={`${panel.label} of the sampled posterior per voxel on the ${grid} voxel grid`}
                />
                <div className="density-legend" aria-hidden="true">
                  <span>low</span>
                  <span className="density-ramp" style={{ background: WIDTH_LEGEND }} />
                  <span>high</span>
                </div>
                <figcaption>
                  {panel.label} of the sampled marginal, windowed over the finite
                  values of its own map.
                </figcaption>
              </figure>
            ))}
          </div>
        </>
      ) : (
        <div>
          <p className="detail" data-testid="posterior-maps-empty">
            The sampled marginal has not been run for these counts yet. The card
            above keeps the Laplace bars by default; the chain costs seconds, so
            it is opt-in.
          </p>
          <button type="button" data-testid="posterior-volume-sample" onClick={onSample}>
            Sample the exact posterior (about 12 s)
          </button>
        </div>
      )}

      <h3>A7 ellipse chain</h3>
      {chain && converged ? (
        <CornerPlot samples={chain} converged={converged} />
      ) : (
        <p className="detail" data-testid="corner-plot-pending">
          {converged
            ? 'Waiting for A7’s ellipse chain…'
            : 'A7’s chain did not converge, so no corner plot is drawn.'}
        </p>
      )}
    </section>
  );
}
