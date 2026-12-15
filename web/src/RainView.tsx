/**
 * The muon rain, drawn and animated.
 *
 * The panel is the same canvas the reconstruction uses — one pixel per voxel,
 * scaled by CSS — so a track lands on the voxel it crossed rather than on an
 * arbitrary 640 × 480 stage. What it adds is the thing no density map can show:
 * that the counts are individual muons arriving at angles, and that the thick
 * directions are visibly sparser than the thin ones.
 *
 * The animation streams the sample in over about a second, in batches painted
 * into one buffer, so the cost is the batch rather than the whole sample. Each
 * frame's cost is measured and reported; that number is this renderer's own
 * budget, not a device's frame rate, and the caption says so.
 *
 * `prefers-reduced-motion: reduce` turns the animation off entirely and paints
 * the finished picture in one pass — the same information, no movement.
 */

import { useEffect, useMemo, useRef, useState } from 'react';

import { paintRain, staticSegments } from './rain.ts';
import type { RainGeometry } from './rain.ts';
import { fallbackNotice } from './renderer.ts';
import type { RendererKind } from './renderer.ts';

export interface RainViewProps {
  /** Packed survivors, `stride` floats each; null before the task lands. */
  tracks: Float32Array | null;
  /** Values per track, as the core reported them. */
  stride: number;
  /** Muons drawn, before survival. */
  generated: number;
  /** Muons that reached their cell. */
  survivors: number;
  /** Round trip of the task, in milliseconds. */
  ms: number;
  /** Scene geometry, so world metres map to voxels. */
  geometry: RainGeometry;
  /**
   * True when this panel is the fallback because no WebGPU/WebGL2 context was
   * available, rather than the Suspense placeholder while the 3D chunk loads.
   */
  degraded?: boolean;
}

/** Frames to spread the reveal over: a second at 60 fps. */
const FRAMES = 60;

/** Whether the reader asked for less motion. */
function prefersReducedMotion(): boolean {
  return (
    typeof matchMedia === 'function' &&
    matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

export function RainView({
  tracks,
  stride,
  generated,
  survivors,
  ms,
  geometry,
  degraded = false,
}: RainViewProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [drawn, setDrawn] = useState(0);
  const [frameMs, setFrameMs] = useState<number | null>(null);
  const [frames, setFrames] = useState(0);
  const [complete, setComplete] = useState(false);
  const [staticOnly, setStaticOnly] = useState(false);

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const context = element.getContext('2d');
    if (!context) {
      // The last rung: no WebGL, and no 2D context either. The sample is drawn
      // as static segments rather than lost, which is the picture a browser that
      // can lay out an SVG but draw nothing else still shows.
      setStaticOnly(true);
      setComplete(true);
      return;
    }
    context.clearRect(0, 0, element.width, element.height);
    setDrawn(0);
    setFrameMs(null);
    setFrames(0);
    setComplete(false);
    if (!tracks || tracks.length === 0) {
      setComplete(true);
      return;
    }
    const count = Math.floor(tracks.length / stride);
    const buffer = new Uint8ClampedArray(geometry.width * geometry.height * 4);
    const show = () => {
      context.putImageData(new ImageData(buffer, geometry.width, geometry.height), 0, 0);
    };

    if (prefersReducedMotion()) {
      // One pass, no animation loop: the picture without the movement.
      const painted = paintRain(tracks, stride, geometry, { buffer });
      show();
      setDrawn(painted.drawn);
      setFrames(1);
      setComplete(true);
      return;
    }

    let painted = 0;
    let frame = 0;
    let running = true;
    const timings: number[] = [];
    const batch = Math.max(1, Math.ceil(count / FRAMES));
    const step = () => {
      if (!running) return;
      const started = performance.now();
      const from = painted;
      const to = Math.min(count, from + batch);
      const result = paintRain(tracks, stride, geometry, { from, to, buffer });
      painted = to;
      show();
      timings.push(performance.now() - started);
      frame += 1;
      setDrawn((previous) => previous + result.drawn);
      setFrames(frame);
      if (painted >= count) {
        const sorted = [...timings].sort((a, b) => a - b);
        setFrameMs(sorted[Math.floor(sorted.length / 2)] ?? null);
        setComplete(true);
        return;
      }
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
    return () => {
      running = false;
    };
  }, [tracks, stride, geometry.width, geometry.height, geometry.h, geometry.origin]);

  const staticLines = useMemo(
    () => (staticOnly && tracks ? staticSegments(tracks, stride, geometry) : []),
    [staticOnly, tracks, stride, geometry.width, geometry.height, geometry.h, geometry.origin],
  );
  const fraction = generated > 0 ? survivors / generated : 0;
  const noticeKind: RendererKind | null = staticOnly ? 'static' : degraded ? 'canvas2d' : null;
  return (
    <figure className="rain">
      {staticOnly ? (
        <svg
          data-testid="rain-static"
          data-tracks={staticLines.length}
          data-survivors={survivors}
          viewBox={`0 0 ${geometry.width} ${geometry.height}`}
          aria-label={`Muon rain: ${survivors} muons of ${generated} drawn reached a detector, ${staticLines.length} drawn as static lines because this browser offered no canvas context.`}
        >
          {staticLines.map((line, index) => (
            <line
              // One line per sampled track, in draw order: the key is its index
              // in that sample and the set does not change without a new sample.
              key={index}
              x1={line.x1}
              y1={line.y1}
              x2={line.x2}
              y2={line.y2}
              strokeWidth={0.4}
              stroke={`rgba(150, 210, 255, ${(0.25 + 0.75 * line.brightness).toFixed(3)})`}
            />
          ))}
        </svg>
      ) : (
        <canvas
          ref={canvas}
          data-testid="rain"
          data-drawn={drawn}
          data-survivors={survivors}
          data-frames={frames}
          data-frame-ms={frameMs ?? ''}
          data-complete={complete}
          width={geometry.width}
          height={geometry.height}
          aria-label={`Muon rain: ${survivors} muons of ${generated} drawn reached a detector, ${drawn} of them drawn crossing the scene.`}
        />
      )}
      {noticeKind && fallbackNotice(noticeKind) ? (
        <p
          className="renderer-banner"
          data-testid="rain-fallback"
          data-renderer-kind={noticeKind}
          role="status"
        >
          {fallbackNotice(noticeKind)}
        </p>
      ) : null}
      <figcaption>
        {generated === 0
          ? 'Waiting for the muon sample…'
          : `${generated.toLocaleString('en-US')} muons drawn from the flux, ${survivors.toLocaleString('en-US')} reached a detector (${(fraction * 100).toFixed(1)}%); ${drawn} of those cross the scene above. Brighter tracks carried more energy. The slice geometry holds the out-of-plane direction at zero, so this is the operator's own plane rather than a volume.`}{' '}
        {frameMs === null
          ? ''
          : `Each frame painted in ${frameMs.toFixed(1)} ms (median of ${frames}); that is this renderer's cost on this machine, not a frame rate on a device.`}{' '}
        {staticOnly
          ? 'This browser offered no canvas context, so the tracks are drawn once as static lines rather than animated. '
          : ''}
        {generated > 0 ? `The sample took ${Math.round(ms)} ms, round trip.` : ''}
      </figcaption>
    </figure>
  );
}
