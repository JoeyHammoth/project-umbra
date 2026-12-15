/**
 * The Characterise view: A10's local point-spread function for one voxel, its
 * coverage rose, and A7's posterior card.
 *
 * The PSF is one column of `(LᵀWL + εI)⁻¹`, drawn on the field's own grid so it
 * is read in the same coordinates as the density. The rose is packed as
 * `[az, zen, weight]` triples; `plot.ts` turns them into geometry, and the view
 * only places the points. Clicking a voxel on the grid — or moving the slider,
 * which is the same control for a keyboard and a screen reader — asks for that
 * voxel's response.
 */

import { useEffect, useRef } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';

import { McmcCard } from './McmcCard';
import type { McmcSummary } from './McmcCard';
import { rampAt } from './ramp.ts';
import { rosePoints } from './plot.ts';

export interface PsfResultState {
  psf: Float32Array;
  coverage: Float32Array;
  voxel: number;
  ms: number;
}

export interface CharacteriseViewProps {
  /** Voxels per row of the scene's grid. */
  grid: number;
  /** Total voxels in the field. */
  cols: number;
  voxel: number;
  onVoxel: (voxel: number) => void;
  result: PsfResultState | null;
  error: string | null;
  mcmc: McmcSummary | null;
}

const ROSE_SIZE = 220;
const ROSE_CENTRE = ROSE_SIZE / 2;
const ROSE_RADIUS = ROSE_SIZE / 2 - 18;

/**
 * Fills an `ImageData` with a PSF, scaled to its own positive maximum.
 *
 * Zero stays black: a voxel the response does not reach is not part of the
 * response, and painting it as the ramp's floor would blur its extent.
 */
export function paintPsf(
  psf: Float32Array,
  width: number,
): { data: Uint8ClampedArray<ArrayBuffer>; height: number; peak: number; max: number } {
  const height = Math.max(1, Math.ceil(psf.length / width));
  const data = new Uint8ClampedArray(width * height * 4);
  let max = 0;
  let peak = 0;
  for (let index = 0; index < psf.length; index += 1) {
    const value = psf[index] ?? 0;
    if (value > max) {
      max = value;
      peak = index;
    }
  }
  for (let index = 0; index < psf.length; index += 1) {
    data[index * 4 + 3] = 255;
    const value = psf[index] ?? 0;
    if (!(value > 0) || max <= 0) continue;
    const [r, g, b] = rampAt(Math.min(1, value / max));
    data[index * 4] = r;
    data[index * 4 + 1] = g;
    data[index * 4 + 2] = b;
  }
  return { data, height, peak, max };
}

export function CharacteriseView({
  grid,
  cols,
  voxel,
  onVoxel,
  result,
  error,
  mcmc,
}: CharacteriseViewProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const painted = result ? paintPsf(result.psf, grid) : null;

  useEffect(() => {
    const canvas = canvasRef.current;
    const context = canvas?.getContext('2d');
    if (!canvas || !context || !painted) return;
    canvas.width = grid;
    canvas.height = painted.height;
    context.putImageData(new ImageData(painted.data, grid, painted.height), 0, 0);
  }, [painted, grid]);

  /** Clicking the PSF grid picks that voxel, so the plot is also the picker. */
  const pick = (event: ReactPointerEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    const x = Math.floor(((event.clientX - rect.left) / rect.width) * grid);
    const y = Math.floor(((event.clientY - rect.top) / rect.height) * painted!.height);
    if (x < 0 || y < 0 || x >= grid || y >= painted!.height) return;
    onVoxel(y * grid + x);
  };

  const points = result ? rosePoints(result.coverage) : [];
  const bins = points.length;
  const dominant = points[0] ?? null;
  const vx = voxel % grid;
  const vy = Math.floor(voxel / grid);

  return (
    <section aria-labelledby="characterise">
      <h2 id="characterise">Characterise</h2>
      <label className="psf-voxel">
        <span>Voxel</span>
        <input
          type="range"
          min={0}
          max={Math.max(0, cols - 1)}
          step={1}
          value={Math.min(voxel, Math.max(0, cols - 1))}
          data-testid="psf-voxel"
          onChange={(event) => onVoxel(Number(event.target.value))}
        />
        <output>
          {voxel} · ({vx}, {vy})
        </output>
      </label>
      <div className="characterise-grid">
        <figure className="psf-figure">
          {error ? (
            <p className="detail" data-testid="psf-error">
              PSF failed: {error}
            </p>
          ) : painted && result ? (
            <>
              <canvas
                ref={canvasRef}
                data-testid="psf"
                data-voxel={result.voxel}
                data-peak-index={painted.peak}
                data-max={painted.max}
                role="img"
                aria-label={`Local point-spread function for voxel ${result.voxel} on the ${grid} × ${painted.height} grid; its largest response is at voxel ${painted.peak}.`}
                onClick={pick}
              />
              <figcaption>
                A10 local PSF for voxel {result.voxel}, scaled to its own maximum
                ({painted.max.toExponential(2)}); the brightest pixel is voxel{' '}
                {painted.peak}. Click the grid to choose another voxel or use the slider.
                Measured round trip: {Math.round(result.ms)} ms.
              </figcaption>
            </>
          ) : (
            <p className="detail" data-testid="psf-status">
              Solving the point-spread function for voxel {voxel}…
            </p>
          )}
        </figure>
        <figure className="psf-figure">
          <svg
            data-testid="coverage-rose"
            role="img"
            data-bins={bins}
            data-voxel={result?.voxel ?? ''}
            viewBox={`0 0 ${ROSE_SIZE} ${ROSE_SIZE}`}
            width={ROSE_SIZE}
            height={ROSE_SIZE}
            aria-label={
              result
                ? `Coverage rose for voxel ${result.voxel}: ${bins} incident direction bins, heaviest weight ${
                    dominant ? dominant.weight.toFixed(3) : '0'
                  }${dominant ? ` at azimuth ${dominant.az.toFixed(2)} rad and zenith ${dominant.zen.toFixed(2)} rad` : ''}.`
                : 'Coverage rose waiting for the voxel response.'
            }
          >
            <circle
              className="rose-ring"
              cx={ROSE_CENTRE}
              cy={ROSE_CENTRE}
              r={ROSE_RADIUS}
            />
            <line
              className="rose-axis"
              x1={ROSE_CENTRE - ROSE_RADIUS}
              x2={ROSE_CENTRE + ROSE_RADIUS}
              y1={ROSE_CENTRE}
              y2={ROSE_CENTRE}
            />
            <line
              className="rose-axis"
              x1={ROSE_CENTRE}
              x2={ROSE_CENTRE}
              y1={ROSE_CENTRE - ROSE_RADIUS}
              y2={ROSE_CENTRE + ROSE_RADIUS}
            />
            {points.map((point, index) => (
              <line
                key={index}
                className="rose-spoke"
                x1={ROSE_CENTRE}
                y1={ROSE_CENTRE}
                x2={ROSE_CENTRE + point.x * ROSE_RADIUS}
                y2={ROSE_CENTRE - point.y * ROSE_RADIUS}
                strokeOpacity={0.25 + 0.75 * point.weight}
              />
            ))}
          </svg>
          <figcaption>
            {result
              ? `Coverage rose for voxel ${result.voxel}: ${bins} direction bins, each spoke's length the bin's share of the rays that touch this voxel.${
                  dominant
                    ? ` The heaviest bin points at azimuth ${dominant.az.toFixed(2)} rad, zenith ${dominant.zen.toFixed(2)} rad (weight ${dominant.weight.toFixed(3)}).`
                    : ' No ray touches this voxel, so the rose is empty.'
                }`
              : 'Coverage rose waiting for the voxel response.'}
          </figcaption>
        </figure>
      </div>
      {mcmc ? <McmcCard mcmc={mcmc} /> : <p className="detail">Waiting for A7's ellipse posterior…</p>}
    </section>
  );
}
