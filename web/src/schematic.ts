/**
 * The Observatory's arithmetic: scene edits, geometry and the schematic paint.
 *
 * The panel is a *schematic*, not a reconstruction. It draws the grid, the
 * primitives the scene document declares, the detector and its angular fan, and
 * the expected counts per ray cell — everything a visitor needs to understand
 * what moving the detector does, without a second rasteriser in JavaScript that
 * could disagree with the Rust one (the density field itself comes from the
 * core, under `EXPECTED`, and is drawn by `DensityView`).
 *
 * Kept out of the component so the edit and the mapping are testable under
 * `node --test`, where there is no canvas.
 */

/** The parts of the §8.1 scene document this module reads. */
export interface SceneGeometry {
  /** Voxels per axis. */
  width: number;
  height: number;
  origin: [number, number];
  h: number;
  /** Flat angular bins of the first detector. */
  bins: number;
  /** Its bin range, radians. */
  binMin: number;
  binMax: number;
  /** Detector position, metres. */
  detector: [number, number];
}

interface SceneDoc {
  detectors: Array<{
    pose: { p: [number, number, number]; n: number[]; up: number[] };
    bins: { flat: { min: number; max: number; bins: number } };
  }>;
  grid: { n: [number, number]; h_m: number; origin_m: [number, number] };
  primitives?: Array<{ kind: string; c?: number[]; half?: number[]; a?: number[]; b?: number[]; r?: number }>;
  voids?: Array<{ kind: string; a?: number[]; b?: number[]; r?: number; c?: number[]; semi?: number[] }>;
}

const parse = (sceneJson: string): SceneDoc => JSON.parse(sceneJson) as SceneDoc;

/** Reads the geometry and the first detector's fan. */
export function sceneGeometry(sceneJson: string): SceneGeometry {
  const doc = parse(sceneJson);
  const [nx, ny] = doc.grid.n;
  const detector = doc.detectors[0]!;
  return {
    width: nx,
    height: ny,
    origin: doc.grid.origin_m,
    h: doc.grid.h_m,
    bins: detector.bins.flat.bins,
    binMin: detector.bins.flat.min,
    binMax: detector.bins.flat.max,
    detector: [detector.pose.p[0], detector.pose.p[1]],
  };
}

/**
 * Moves the first detector to `x` (metres) and returns the scene document.
 *
 * Only the pose's `x` changes, so the content key changes exactly when the
 * geometry does: a drag that returns to its start rebuilds nothing, because the
 * key it hashes to is the key the worker already has.
 */
export function moveDetector(sceneJson: string, x: number): string {
  const doc = parse(sceneJson);
  const detector = doc.detectors[0];
  if (!detector) throw new Error('the scene has no detector to move');
  const next = Math.round(x * 1000) / 1000;
  // An unchanged pose returns the caller's own string. A re-serialised document
  // would differ from the one on disk by whitespace alone, and the page would
  // rebuild the whole pipeline on mount for a scene that had not changed.
  if (detector.pose.p[0] === next) return sceneJson;
  detector.pose.p[0] = next;
  return JSON.stringify(doc);
}

/** World rectangle the schematic covers: the grid, the void band, the detector. */
export interface ViewBounds {
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
}

export function viewBounds(geometry: SceneGeometry): ViewBounds {
  const width = geometry.width * geometry.h;
  const height = geometry.height * geometry.h;
  return {
    minX: geometry.origin[0] - 2,
    maxX: geometry.origin[0] + width + 2,
    minY: Math.min(geometry.origin[1] - 2.5, geometry.detector[1] - 1),
    // A metre of headroom: the grid's top boundary is a line, and a line on
    // the last pixel row is half clipped.
    maxY: geometry.origin[1] + height + 1,
  };
}

/** World metres → canvas pixels for a `width × height` canvas. */
export function projector(
  bounds: ViewBounds,
  width: number,
  height: number,
): (x: number, y: number) => [number, number] {
  const sx = width / (bounds.maxX - bounds.minX);
  const sy = height / (bounds.maxY - bounds.minY);
  return (x: number, y: number) => [
    (x - bounds.minX) * sx,
    height - (y - bounds.minY) * sy,
  ];
}

/** Colours used by the schematic, matched to the page's palette. */
const INK = '#e8edf5';
const MUTED = '#5b6a80';
const ACCENT = '#f2c14e';
const RULE = '#1d2430';

/**
 * Paints the schematic: grid, primitives, detector marker and the fan.
 *
 * Returns what it drew so a caller can assert it happened; a canvas that exists
 * and never painted is the failure this shape is meant to make visible.
 */
/** A painted buffer, wrapped into an `ImageData` by the component. */
export interface PaintedImage {
  width: number;
  height: number;
  data: Uint8ClampedArray<ArrayBuffer>;
}

export function paintObservatory(
  sceneJson: string,
  x: number,
  width = 320,
  height = 296,
): { drawn: number } & PaintedImage {
  const geometry = sceneGeometry(sceneJson);
  const doc = parse(sceneJson);
  const bounds = viewBounds(geometry);
  const at = projector(bounds, width, height);
  const data = new Uint8ClampedArray(width * height * 4);
  const pixels = data;
  let drawn = 0;

  const plot = (px: number, py: number, colour: [number, number, number], alpha = 255) => {
    const column = Math.round(px);
    const row = Math.round(py);
    if (column < 0 || row < 0 || column >= width || row >= height) return;
    const index = (row * width + column) * 4;
    pixels[index] = colour[0];
    pixels[index + 1] = colour[1];
    pixels[index + 2] = colour[2];
    pixels[index + 3] = alpha;
  };
  const rgb = (hex: string): [number, number, number] => [
    parseInt(hex.slice(1, 3), 16),
    parseInt(hex.slice(3, 5), 16),
    parseInt(hex.slice(5, 7), 16),
  ];
  const line = (
    x0: number,
    y0: number,
    x1: number,
    y1: number,
    colour: [number, number, number],
    alpha = 255,
  ) => {
    const steps = Math.ceil(Math.max(Math.abs(x1 - x0), Math.abs(y1 - y0)));
    for (let step = 0; step <= steps; step += 1) {
      const t = steps === 0 ? 0 : step / steps;
      plot(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, colour, alpha);
    }
  };

  // Grid cells, one stroke per voxel boundary.
  const [gx0, gy0] = at(geometry.origin[0], geometry.origin[1]);
  const [gx1, gy1] = at(
    geometry.origin[0] + geometry.width * geometry.h,
    geometry.origin[1] + geometry.height * geometry.h,
  );
  for (let column = 0; column <= geometry.width; column += 1) {
    const px = gx0 + ((gx1 - gx0) * column) / geometry.width;
    line(px, Math.min(gy0, gy1), px, Math.max(gy0, gy1), rgb(RULE));
  }
  for (let row = 0; row <= geometry.height; row += 1) {
    const py = gy0 + ((gy1 - gy0) * row) / geometry.height;
    line(Math.min(gx0, gx1), py, Math.max(gx0, gx1), py, rgb(RULE));
  }

  // The solids the document declares, as their own outlines.
  for (const solid of doc.primitives ?? []) {
    if (solid.kind === 'box' && solid.c && solid.half) {
      const [cx, cy] = solid.c;
      const [hx, hy] = solid.half;
      const corners: Array<[number, number]> = [
        [cx - hx, cy - hy],
        [cx + hx, cy - hy],
        [cx + hx, cy + hy],
        [cx - hx, cy + hy],
      ];
      for (let corner = 0; corner < 4; corner += 1) {
        const [ax, ay] = at(...corners[corner]!);
        const [bx, by] = at(...corners[(corner + 1) % 4]!);
        line(ax, ay, bx, by, rgb(MUTED));
      }
    }
  }
  for (const void_ of doc.voids ?? []) {
    // Dashed: a void is the thing being looked for, not a solid it can draw.
    if (void_.kind === 'capsule' && void_.a && void_.b && void_.r) {
      const [ax, ay] = at(void_.a[0]!, void_.a[1]!);
      const [bx, by] = at(void_.b[0]!, void_.b[1]!);
      const steps = Math.ceil(Math.hypot(bx - ax, by - ay));
      for (let step = 0; step < steps; step += 4) {
        const t0 = step / steps;
        const t1 = Math.min(1, (step + 2) / steps);
        line(
          ax + (bx - ax) * t0,
          ay + (by - ay) * t0,
          ax + (bx - ax) * t1,
          ay + (by - ay) * t1,
          rgb(ACCENT),
        );
      }
    }
  }

  // The fan: one line per angular bin, from the detector into the scene.
  const [dx, dy] = at(x, geometry.detector[1]);
  const span = geometry.binMax - geometry.binMin;
  for (let bin = 0; bin < geometry.bins; bin += 1) {
    const phi = geometry.binMin + (span * (bin + 0.5)) / geometry.bins;
    const reach = Math.max(bounds.maxX - bounds.minX, bounds.maxY - bounds.minY);
    const [ex, ey] = at(x + Math.sin(phi) * reach, geometry.detector[1] + Math.cos(phi) * reach);
    line(dx, dy, ex, ey, rgb(MUTED), 96);
  }
  // The detector itself, after the fan so it is not painted over.
  for (let offset = -3; offset <= 3; offset += 1) {
    plot(dx + offset, dy, rgb(INK));
    plot(dx, dy + offset, rgb(ACCENT));
  }
  drawn = 1 + geometry.bins;

  return { drawn, width, height, data };
}

/**
 * Paints the expected counts, one bar per ray cell.
 *
 * Bars are scaled to the largest cell, and the scale is returned so the caption
 * can print it: a chart normalised to its own peak without saying so invites the
 * reader to compare two exposures that are not comparable.
 */
export function paintCounts(
  counts: ArrayLike<number>,
  width = 320,
  height = 64,
): { peak: number } & PaintedImage {
  const data = new Uint8ClampedArray(width * height * 4);
  const pixels = data;
  let peak = 0;
  for (let index = 0; index < counts.length; index += 1) {
    peak = Math.max(peak, counts[index] ?? 0);
  }
  const slot = counts.length === 0 ? width : width / counts.length;
  for (let index = 0; index < counts.length; index += 1) {
    const value = peak > 0 ? (counts[index] ?? 0) / peak : 0;
    // A zero count paints nothing: a one-pixel floor would read as "some".
    const barHeight = value > 0 ? Math.max(1, Math.round(value * (height - 4))) : 0;
    const left = Math.round(index * slot);
    const right = Math.max(left + 1, Math.round((index + 1) * slot) - 1);
    for (let column = left; column < right; column += 1) {
      for (let row = 0; row < barHeight; row += 1) {
        const y = height - 1 - row;
        const at = (y * width + column) * 4;
        pixels[at] = 0xf2;
        pixels[at + 1] = 0xc1;
        pixels[at + 2] = 0x4e;
        pixels[at + 3] = 255;
      }
    }
  }
  return { peak, width, height, data };
}
