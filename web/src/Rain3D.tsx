/**
 * The muon rain as geometry rather than pixels (A12, spec §5.10).
 *
 * The 2D panel paints one pixel per voxel, which is the right picture for a
 * field but the wrong one for individuals: it cannot show a track at an angle
 * through the volume, and its cost is the canvas rather than the geometry. This
 * renderer uploads every survivor as one line segment in one buffer and draws
 * them in a single call, so the sample's size stops being the frame's cost.
 *
 * It is a lazily imported chunk: three.js is a big dependency and the landing
 * route's budget (250 KiB gzip) should not pay for a picture that only appears
 * once the event sample exists. `check:budget` charges only eagerly loaded
 * modules, so the split is what keeps that claim true.
 *
 * The frame timing here is measured, and it is this machine's: the caption says
 * so, and `data-renderer` reports which WebGL implementation drew it, because
 * "60 fps on a desktop" is not a claim software rendering in a headless browser
 * can support.
 */

import { useEffect, useRef, useState } from 'react';
import * as THREE from 'three';

import type { RainGeometry } from './rain.ts';
import { fallbackNotice } from './renderer.ts';
import type { RendererKind } from './renderer.ts';

export interface Rain3DProps {
  /** Packed survivors, `stride` floats each: detector, origin, direction, energy, opacity. */
  tracks: Float32Array;
  /** Values per track, as the core reported them. */
  stride: number;
  /** Scene geometry, so world metres map to the view. */
  geometry: RainGeometry;
  /** Muons drawn, before survival. */
  generated: number;
  /** Muons that reached their cell. */
  survivors: number;
  /** Round trip of the event task, in milliseconds. */
  ms: number;
}

/** Frames the reveal spans: one second at 60 fps. */
const FRAMES = 60;

/**
 * Frames the device recorder draws after the reveal, when it was asked for.
 *
 * Three seconds at 60 fps: enough that the 95th percentile is the sixth worst
 * frame rather than a single hiccup, short enough that a reader on a phone does
 * not wait. The number it produces is the one #23's device criterion needs and
 * that headless Chrome cannot supply — software rendering here says what the
 * sample costs, not what a GPU would do with it.
 */
const PERF_FRAMES = 180;

/** Metres of track drawn either side of the origin, so a segment crosses the view. */
const SPAN_M = 9;

/** The slice of a renderer this stage needs, so WebGPU and WebGL2 share a path. */
interface StageRenderer {
  domElement: HTMLCanvasElement;
  setPixelRatio(ratio: number): void;
  setSize(width: number, height: number): void;
  setClearColor(colour: number, alpha: number): void;
  render(scene: THREE.Scene, camera: THREE.Camera): void;
  dispose(): void;
}

/**
 * Builds the best renderer this browser can run: WebGPU when an adapter is
 * offered, otherwise WebGL2. A WebGPU initialisation failure falls through to
 * WebGL2 rather than leaving the panel blank, because no feature depends on
 * WebGPU being everywhere.
 */
async function createStage(): Promise<{
  renderer: StageRenderer;
  kind: RendererKind;
  name: string;
} | null> {
  try {
    const gpu = (navigator as unknown as {
      gpu?: { requestAdapter?: () => Promise<unknown | null> };
    }).gpu;
    const adapter = gpu?.requestAdapter ? await gpu.requestAdapter() : null;
    if (adapter) {
      const { WebGPURenderer } = await import('three/webgpu');
      const renderer = new WebGPURenderer({ antialias: false });
      await renderer.init();
      return {
        renderer: renderer as unknown as StageRenderer,
        kind: 'webgpu',
        name: 'WebGPU',
      };
    }
  } catch {
    // WebGPU is optional; fall through to WebGL2.
  }
  try {
    const renderer = new THREE.WebGLRenderer({ antialias: false });
    const gl = renderer.getContext();
    const info = gl.getExtension('WEBGL_debug_renderer_info');
    return {
      renderer,
      kind: 'webgl2',
      name: info
        ? String(gl.getParameter(info.UNMASKED_RENDERER_WEBGL))
        : 'WebGL (name withheld)',
    };
  } catch {
    return null;
  }
}

/** Whether the reader asked for less motion. */
function prefersReducedMotion(): boolean {
  return (
    typeof matchMedia === 'function' &&
    matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

/**
 * Whether the page was opened with `?perf=1`.
 *
 * A query flag rather than a button because the recorder is for whoever has the
 * hardware: the reader loads the address on a phone or a laptop, copies the line
 * the caption prints, and pastes it with the device name. A control on the page
 * would invite every visitor to measure a machine nobody is asking about.
 */
function perfRequested(): boolean {
  return (
    typeof location !== 'undefined' &&
    new URLSearchParams(location.search).get('perf') === '1'
  );
}

/** Median of a list, or null when it is empty. */
function median(values: number[]): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)] ?? null;
}

/** Nearest-rank percentile of a list, or null when it is empty. */
function percentile(values: number[], fraction: number): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const rank = Math.ceil(fraction * sorted.length) - 1;
  return sorted[Math.min(sorted.length - 1, Math.max(0, rank))] ?? null;
}

/** What `?perf=1` measured, once it has finished measuring. */
interface Perf {
  /**Frames drawn after the reveal.*/
  frames: number;
  /** Median and 95th percentile of one frame's paint, in milliseconds. */
  paint50: number;
  paint95: number;
  /** The same two for the gap between frame callbacks. */
  gap50: number;
  gap95: number;
}

export default function Rain3D({
  tracks,
  stride,
  geometry,
  generated,
  survivors,
  ms,
}: Rain3DProps) {
  const host = useRef<HTMLDivElement>(null);
  const [drawn, setDrawn] = useState(0);
  const [frameMs, setFrameMs] = useState<number | null>(null);
  const [intervalMs, setIntervalMs] = useState<number | null>(null);
  const [frames, setFrames] = useState(0);
  const [complete, setComplete] = useState(false);
  const [rendererName, setRendererName] = useState('');
  const [rendererKind, setRendererKind] = useState<RendererKind | null>(null);
  const [perf, setPerf] = useState<Perf | null>(null);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const count = Math.floor(tracks.length / stride);
    setDrawn(0);
    setFrameMs(null);
    setIntervalMs(null);
    setFrames(0);
    setComplete(false);
    setPerf(null);
    setRendererKind(null);

    let running = true;
    let teardown: () => void = () => {};

    void (async () => {
      const stage = await createStage();
      if (!running) {
        stage?.renderer.dispose();
        return;
      }
      if (!stage) {
        // No WebGL after all: the caller's capability probe said there was, but a
        // context can still refuse. Complete without a picture rather than hang.
        setComplete(true);
        setRendererName('unavailable');
        return;
      }
      const { renderer, kind, name } = stage;
      setRendererKind(kind);
      setRendererName(name);
      const view = Math.max(geometry.width, geometry.height) * geometry.h;
      const half = view / 2 + 1;
      const camera = new THREE.OrthographicCamera(-half, half, half, -half, 0.1, 100);
      camera.position.set(0, 0, 10);
      renderer.setPixelRatio(1);
      renderer.setSize(
        Math.max(1, element.clientWidth || 480),
        Math.max(1, element.clientHeight || 240),
      );
      renderer.setClearColor(0x0b0f14, 1);
      element.appendChild(renderer.domElement);

      const scene = new THREE.Scene();
    // The slice is z = 0: one segment per survivor, both ends in the plane the
    // operator was built on, so a track cannot claim a depth the data lacks.
    const positions = new Float32Array(count * 6);
    const colours = new Float32Array(count * 6);
    let peak = 0;
    for (let index = 0; index < count; index += 1) {
      peak = Math.max(peak, tracks[index * stride + 7] ?? 0);
    }
    for (let index = 0; index < count; index += 1) {
      const base = index * stride;
      const ox = tracks[base + 1] ?? 0;
      const oy = tracks[base + 2] ?? 0;
      const dx = tracks[base + 4] ?? 0;
      const dy = tracks[base + 5] ?? 0;
      const norm = Math.hypot(dx, dy) || 1;
      const ux = dx / norm;
      const uy = dy / norm;
      positions.set(
        [
          ox - ux * SPAN_M,
          oy - uy * SPAN_M,
          0,
          ox + ux * SPAN_M,
          oy + uy * SPAN_M,
          0,
        ],
        index * 6,
      );
      // Energy sets the warmth, normalised to the sample's own peak: the same
      // choice the 2D panel makes, so the two views agree.
      const energy = peak > 0 ? Math.min(1, (tracks[base + 7] ?? 0) / peak) : 0;
      const colour = new THREE.Color().setHSL(0.58 - 0.55 * energy, 0.85, 0.45 + 0.25 * energy);
      colours.set([colour.r, colour.g, colour.b, colour.r, colour.g, colour.b], index * 6);
    }
    const positionAttribute = new THREE.BufferAttribute(positions, 3);
    const colourAttribute = new THREE.BufferAttribute(colours, 3);
    const lineGeometry = new THREE.BufferGeometry();
    lineGeometry.setAttribute('position', positionAttribute);
    lineGeometry.setAttribute('color', colourAttribute);
    const material = new THREE.LineBasicMaterial({
      vertexColors: true,
      transparent: true,
      opacity: 0.55,
    });
    const lines = new THREE.LineSegments(lineGeometry, material);
    scene.add(lines);

    const total = count * 2;
    lineGeometry.setDrawRange(0, 0);
    const show = (progress: number) => {
      lineGeometry.setDrawRange(0, Math.floor(total * Math.min(1, progress)));
      renderer.render(scene, camera);
    };

      const dispose = () => {
        lineGeometry.dispose();
        material.dispose();
        renderer.dispose();
        renderer.domElement.remove();
      };
      teardown = dispose;

      if (prefersReducedMotion() || count === 0) {
        const started = performance.now();
        lineGeometry.setDrawRange(0, total);
        renderer.render(scene, camera);
        setFrameMs(performance.now() - started);
        setFrames(1);
        setDrawn(count);
        setComplete(true);
        return;
      }

      let frame = 0;
      let last: number | null = null;
      const timings: number[] = [];
      const intervals: number[] = [];
      const step = () => {
        if (!running) return;
        const started = performance.now();
        if (last !== null) intervals.push(started - last);
        last = started;
        frame += 1;
        show(frame / FRAMES);
        // The paint, not the frame: `performance.now` around the draw is what
        // scales with the sample, while the gap between callbacks is the tab's
        // cadence and says nothing about this renderer.
        timings.push(performance.now() - started);
        setFrames(frame);
        setDrawn(Math.round(count * Math.min(1, frame / FRAMES)));
        if (frame >= FRAMES) {
          setFrameMs(median(timings));
          setIntervalMs(median(intervals));
          setDrawn(count);
          setComplete(true);
          // The device recorder, only when the address asked for it. It draws the
          // finished picture again for a while: no new geometry, no new samples,
          // just the frame cost of the renderer that is already there, which is
          // what a frame rate is made of.
          if (perfRequested()) {
            let previous: number | null = null;
            let extra = 0;
            const paint: number[] = [];
            const gaps: number[] = [];
            const bench = () => {
              if (!running) return;
              const began = performance.now();
              if (previous !== null) gaps.push(began - previous);
              previous = began;
              renderer.render(scene, camera);
              paint.push(performance.now() - began);
              extra += 1;
              if (extra >= PERF_FRAMES) {
                const paint50 = percentile(paint, 0.5);
                const paint95 = percentile(paint, 0.95);
                const gap50 = percentile(gaps, 0.5);
                const gap95 = percentile(gaps, 0.95);
                if (paint50 !== null && paint95 !== null && gap50 !== null && gap95 !== null) {
                  setPerf({ frames: extra, paint50, paint95, gap50, gap95 });
                }
                return;
              }
              requestAnimationFrame(bench);
            };
            requestAnimationFrame(bench);
          }
          return;
        }
        requestAnimationFrame(step);
      };
      requestAnimationFrame(step);
    })();
    return () => {
      running = false;
      teardown();
    };
  }, [tracks, stride, geometry.width, geometry.height, geometry.h]);

  const fraction = generated > 0 ? survivors / generated : 0;
  return (
    <figure className="rain">
      <div
        ref={host}
        className="rain3d"
        data-testid="rain3d"
        data-drawn={drawn}
        data-survivors={survivors}
        data-frames={frames}
        data-frame-ms={frameMs ?? ''}
        data-interval-ms={intervalMs ?? ''}
        data-renderer={rendererName}
        data-renderer-kind={rendererKind ?? ''}
        data-complete={complete}
        data-perf-frames={perf?.frames ?? ''}
        data-perf-p50={perf?.paint50 ?? ''}
        data-perf-p95={perf?.paint95 ?? ''}
        role="img"
        aria-label={`Muon rain in 3D: ${survivors} muons of ${generated} reached a detector, ${drawn} tracks drawn as line segments in one buffer.`}
            />
      {rendererKind && fallbackNotice(rendererKind) ? (
        <p
          className="renderer-banner"
          data-testid="rain-fallback"
          data-renderer-kind={rendererKind}
          role="status"
        >
          {fallbackNotice(rendererKind)}
        </p>
      ) : null}
      <figcaption>
        {generated === 0
          ? 'Waiting for the muon sample…'
          : `${generated.toLocaleString('en-US')} muons drawn from the flux, ${survivors.toLocaleString('en-US')} reached a detector (${(fraction * 100).toFixed(1)}%); ${drawn} tracks are drawn above as ${segmentCount(tracks, stride)} line segments in one buffer, brighter for more energy. `}
        {frameMs === null
          ? ''
          : `Median paint ${frameMs.toFixed(2)} ms per frame over ${frames}${intervalMs === null ? '' : `, with a ${intervalMs.toFixed(1)} ms gap between frames`} on ${rendererName || 'this renderer'}. The paint is what the sample costs; the gap is the tab's cadence. Both are this machine's numbers, not a device profile. `}
        {perf === null ? '' : (
          <span
            data-testid="rain-perf"
            data-frames={perf.frames}
            data-p50={perf.paint50}
            data-p95={perf.paint95}
            data-gap-p50={perf.gap50}
            data-gap-p95={perf.gap95}
          >
            `?perf=1` drew {perf.frames} further frames on {rendererName || 'this renderer'}:
            median paint {perf.paint50.toFixed(2)} ms (95th {perf.paint95.toFixed(2)}),{' '}
            {perf.gap50.toFixed(1)} ms between frames (95th {perf.gap95.toFixed(1)}). Copy
            this line with the device name into #23 — that is what the 60 fps desktop and
            30 fps mobile criterion is measured on.{' '}
          </span>
        )}
        {generated > 0 ? `The sample took ${Math.round(ms)} ms, round trip.` : ''}
      </figcaption>
    </figure>
  );
}

/** Segments the buffer holds, for the caption. */
function segmentCount(tracks: Float32Array, stride: number): number {
  return stride > 0 ? Math.floor(tracks.length / stride) : 0;
}
