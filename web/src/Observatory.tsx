/**
 * The Observatory: where a visitor meets the experiment.
 *
 * Drag the detector along the trench, or use the slider (which is the same
 * control for a keyboard and for a screen reader), and the fan and the expected
 * counts follow. The panel keeps its own light pipeline — `BUILD_SYSTEM` →
 * `EXPECTED` → `SIMULATE` — so the picture updates at scrubbing speed, while the
 * reconstruction below re-runs when the detector settles. Every task is content
 * addressed, so the heavier work reuses the operator this panel already built.
 *
 * What it draws is a schematic: the grid, the solids the scene document
 * declares, the detector and its angular fan, and one bar per ray cell. It is
 * deliberately not a reconstruction — the density field is the core's, drawn by
 * `DensityView` with its uncertainty beside it — so there is no second
 * rasteriser in JavaScript to disagree with the one the physics is tested
 * against.
 */

import { useEffect, useMemo, useRef, useState } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';

import { ComputeBus, contentKey } from './compute/bus';
import type { CachedResult, CacheStore } from './compute/bus';
import { createBrowserHost } from './compute/workers';
import {
  moveDetector,
  paintCounts,
  paintObservatory,
  projector,
  sceneGeometry,
  viewBounds,
} from './schematic.ts';

export interface ObservatoryProps {
  /** The scene document as committed, the same one the reconstruction runs on. */
  sceneJson: string;
  /** Exposure in seconds; the page's single source of truth. */
  exposure: number;
  /** When the detector settles, the page rebuilds on the new document. */
  onSceneChange: (sceneJson: string) => void;
}

/**
 * A cache that never stores anything.
 *
 * The observatory's chain keeps its state in the worker that built it: a cached
 * `EXPECTED` result would be handed back while the worker held no λ for the
 * `SIMULATE` that follows, and that task would fail with `unknown_system`. So
 * this bus recomputes, and the cost is one operator build per detector position.
 */
class NoCache implements CacheStore {
  async get(): Promise<CachedResult | undefined> {
    return undefined;
  }

  async set(): Promise<void> {}
}

let light: ComputeBus | null = null;

/**
 * The panel's own worker: one thread, no cache, so every step of the chain runs
 * where the previous one left its state.
 *
 * Separate from the page's pool on purpose — the pool schedules any task on any
 * free worker, which is fine for tasks the cache already answered and wrong for
 * a chain being built for the first time. One extra worker keeps the panel's
 * scrubbing from racing the reconstruction.
 */
function lightBus(): ComputeBus {
  return (light ??= new ComputeBus({ host: createBrowserHost(2), cache: new NoCache() }));
}

/** Where the detector trench runs, in metres. Outside the grid on both ends. */
const X_MIN = -7;
const X_MAX = 7;

export function Observatory({ sceneJson, exposure, onSceneChange }: ObservatoryProps) {
  const sceneCanvas = useRef<HTMLCanvasElement>(null);
  const countsCanvas = useRef<HTMLCanvasElement>(null);
  const geometry = useMemo(() => sceneGeometry(sceneJson), [sceneJson]);
  const [x, setX] = useState(geometry.detector[0]);
  const [view, setView] = useState<{
    counts: Uint32Array;
    lambda: Float32Array;
    ms: number;
  } | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState('');
  const [redrawMs, setRedrawMs] = useState<number | null>(null);

  // The document this panel would commit: the page's scene with the detector at
  // the dragged position. Rebuilding it from the scene on every step means a
  // committed change and a drag can never disagree about the physics.
  const draft = useMemo(() => moveDetector(sceneJson, x), [sceneJson, x]);

  // Announce every move, so the position is not a purely visual state.
  useEffect(() => {
    setAnnouncement(`Detector at x = ${x.toFixed(2)} m.`);
  }, [x]);

  // Commit after the drag settles. `draft === sceneJson` means the document is
  // already the page's, so committing would rebuild for nothing.
  useEffect(() => {
    if (draft === sceneJson) return;
    const timer = setTimeout(() => onSceneChange(draft), 400);
    return () => clearTimeout(timer);
  }, [draft, sceneJson, onSceneChange]);

  // The light pipeline: the fan and the counts, at scrubbing speed.
  useEffect(() => {
    let live = true;
    const started = performance.now();
    void (async () => {
      try {
        const bus = lightBus();
        const buildPayload = { sceneJson: draft };
        const build = await bus.submit({
          id: crypto.randomUUID(),
          kind: 'BUILD_SYSTEM',
          key: await contentKey('BUILD_SYSTEM', buildPayload),
          priority: 0,
          payload: buildPayload,
        });
        const expectedPayload = { systemKey: build.systemKey };
        const expectedKey = await contentKey('EXPECTED', expectedPayload);
        const expected = await bus.submit({
          id: crypto.randomUUID(),
          kind: 'EXPECTED',
          key: expectedKey,
          priority: 0,
          payload: expectedPayload,
        });
        const simulatePayload = { expectedKey, seed: '7', exposureSeconds: exposure };
        const counts = await bus.submit({
          id: crypto.randomUUID(),
          kind: 'SIMULATE',
          key: await contentKey('SIMULATE', simulatePayload),
          priority: 0,
          payload: simulatePayload,
        });
        if (!live) return;
        const ms = performance.now() - started;
        setView({
          counts: counts.counts as Uint32Array,
          lambda: expected.lambda as Float32Array,
          ms,
        });
        setRedrawMs(ms);
        setFailure(null);
      } catch (error) {
        if (!live) return;
        setFailure(error instanceof Error ? error.message : String(error));
      }
    })();
    return () => {
      live = false;
    };
  }, [draft, exposure]);

  // Paint the schematic; it depends on the detector position, not on the tasks.
  useEffect(() => {
    const canvas = sceneCanvas.current;
    const context = canvas?.getContext('2d');
    if (!canvas || !context) return;
    const painted = paintObservatory(draft, x, canvas.width, canvas.height);
    context.putImageData(new ImageData(painted.data, painted.width, painted.height), 0, 0);
  }, [draft, x]);

  // Paint the counts when they land.
  useEffect(() => {
    const canvas = countsCanvas.current;
    const context = canvas?.getContext('2d');
    if (!canvas || !context) return;
    context.clearRect(0, 0, canvas.width, canvas.height);
    if (!view) return;
    const painted = paintCounts(view.counts, canvas.width, canvas.height);
    context.putImageData(new ImageData(painted.data, painted.width, painted.height), 0, 0);
  }, [view]);

  /** Pointer drag: hit the canvas anywhere on the trench and the detector follows. */
  const drag = (event: ReactPointerEvent<HTMLCanvasElement>) => {
    const canvas = sceneCanvas.current;
    if (!canvas || event.buttons === 0) return;
    const bounds = viewBounds(geometry);
    const rect = canvas.getBoundingClientRect();
    const fraction = (event.clientX - rect.left) / rect.width;
    const world = bounds.minX + fraction * (bounds.maxX - bounds.minX);
    setX(Math.min(X_MAX, Math.max(X_MIN, Math.round(world * 20) / 20)));
  };

  const [detectorX, detectorY] = projector(viewBounds(geometry), 320, 296)(x, geometry.detector[1]);
  const totalEvents = view ? view.counts.reduce((sum, count) => sum + count, 0) : 0;
  const peakCount = view ? view.counts.reduce((peak, count) => Math.max(peak, count), 0) : 0;
  const fidelity = (JSON.parse(sceneJson) as { physics: { level: string } }).physics.level;

  return (
    <section aria-labelledby="observatory">
      <h2 id="observatory">Observatory</h2>
      <div className="observatory">
        <canvas
          ref={sceneCanvas}
          data-testid="observatory-scene"
          data-detector-x={x}
          data-detector-px={detectorX.toFixed(1)}
          data-detector-py={detectorY.toFixed(1)}
          width={320}
          height={296}
          onPointerDown={drag}
          onPointerMove={drag}
          aria-hidden="true"
        />
        <div className="observatory-side">
          <label className="detector">
            <span>Detector position · x (m)</span>
            <input
              type="range"
              min={X_MIN}
              max={X_MAX}
              step={0.05}
              value={x}
              aria-describedby="detector-help"
              onChange={(event) => setX(Number(event.target.value))}
            />
            <output data-testid="detector-x">{x.toFixed(2)} m</output>
          </label>
          <p id="detector-help" className="detail">
            Drag the schematic or use the slider — the slider is the same control for
            a keyboard and for a screen reader, so the position is never only visual.
            The detector sits in a trench below the scene; moving it changes which
            directions see rock and which see the corridor.
          </p>
          <p role="status" data-testid="detector-announce">
            {announcement}
          </p>
          <div className="card" data-testid="observatory-card">
            <p>
              <strong>{fidelity}</strong> fidelity ·{(exposure / 3600).toFixed(1)} h exposure ·{' '}
              {view ? `${totalEvents.toLocaleString('en-US')} counts in ${view.counts.length} cells` : 'waiting for counts…'}
            </p>
            <p className="detail">
              {failure
                ? `The light pipeline failed: ${failure}`
                : view
                  ? `Fan and counts rebuilt in ${Math.round(view.ms)} ms, round trip — the operator and λ are reused when only the exposure moves.`
                  : 'Building the operator for this detector position…'}
            </p>
          </div>
        </div>
      </div>
      <figure className="counts">
        <canvas
          ref={countsCanvas}
          data-testid="observatory-counts"
          data-peak={peakCount}
          width={320}
          height={64}
          aria-hidden="true"
        />
        <figcaption>
          Expected counts per ray cell, scaled to the largest cell
          {view ? ` (${peakCount} counts)` : ''}. Bars are not
          normalised across exposures, and λ is shown for the exposure above.
        </figcaption>
      </figure>
      <p className="detail" data-testid="observatory-ms" data-redraw-ms={redrawMs ?? ''}>
        {redrawMs === null
          ? 'No redraw measured yet.'
          : `Last redraw measured ${Math.round(redrawMs)} ms here, round trip.`}
      </p>
    </section>
  );
}
