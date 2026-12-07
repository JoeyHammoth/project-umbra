/**
 * The muon rain: A12's surviving tracks, projected onto the scene.
 *
 * Each track is a line through the grid at its own angle, drawn from wherever it
 * enters the canvas to the detector that counted it. The picture is the physics
 * made visible: a cell whose rock is thick shows a sparse, hard rain, and the one
 * looking through the chamber is dense and soft.
 *
 * The tracks arrive as one packed buffer. `stride` comes from the core rather
 * than being repeated here, so a changed layout is a value this module reads
 * instead of an offset this module guesses. The arithmetic lives in this file
 * (not the component) so it can be tested under `node --test` with no canvas.
 */

/** Scene geometry, in the same units the density view uses. */
export interface RainGeometry {
  /** Voxels per row. */
  width: number;
  /** Rows. */
  height: number;
  /** World position of the first cell's corner, metres. */
  origin: [number, number];
  /** Voxel size, metres. */
  h: number;
}

/** One track, unpacked. */
export interface RainTrack {
  det: number;
  origin: [number, number, number];
  direction: [number, number, number];
  energyGev: number;
  opacityGcm2: number;
}

/** Reads track `index` from the packed buffer. */
export function trackAt(data: ArrayLike<number>, stride: number, index: number): RainTrack {
  const at = index * stride;
  if (stride < 9 || at + 9 > data.length) {
    throw new Error(`track ${index} of ${stride}-float tracks is past the ${data.length} floats`);
  }
  return {
    det: data[at] ?? 0,
    origin: [data[at + 1] ?? 0, data[at + 2] ?? 0, data[at + 3] ?? 0],
    direction: [data[at + 4] ?? 0, data[at + 5] ?? 0, data[at + 6] ?? 0],
    energyGev: data[at + 7] ?? 0,
    opacityGcm2: data[at + 8] ?? 0,
  };
}

/**
 * Liang–Barsky clip of the segment `p0 + t·d` to `[0, width] × [0, height]`.
 *
 * Returns the visible endpoints, or `null` when the segment misses the box. A
 * track that points away from the scene is dropped here rather than drawn as a
 * full-height line off the edge.
 */
export function clipSegment(
  x0: number,
  y0: number,
  dx: number,
  dy: number,
  width: number,
  height: number,
): [number, number, number, number] | null {
  let enter = 0;
  let leave = 1;
  const p = [-dx, dx, -dy, dy];
  const q = [x0, width - x0, y0, height - y0];
  for (let edge = 0; edge < 4; edge += 1) {
    const pEdge = p[edge]!;
    const qEdge = q[edge]!;
    if (pEdge === 0) {
      if (qEdge < 0) return null;
      continue;
    }
    const r = qEdge / pEdge;
    if (pEdge < 0) {
      if (r > leave) return null;
      if (r > enter) enter = r;
    } else {
      if (r < enter) return null;
      if (r < leave) leave = r;
    }
  }
  return [x0 + enter * dx, y0 + enter * dy, x0 + leave * dx, y0 + leave * dy];
}

/** One track as a pixel-space segment, for the static rung. */
export interface RainSegment {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  /** 0 to 1, energy over the ceiling: the same brightness `paintRain` uses. */
  brightness: number;
}

/**
 * The sample as pixel-space segments, for a browser with no canvas context.
 *
 * Same projection, same clip, same brightness as `paintRain`, so the static
 * picture is the animated one's last frame rather than a second drawing of the
 * scene that could disagree with it. `limit` caps the work and the SVG's size:
 * a reader who needs every track has the animated panel or the 3D chunk.
 */
export function staticSegments(
  tracks: ArrayLike<number>,
  stride: number,
  geometry: RainGeometry,
  limit = 600,
  ceiling = ENERGY_CEILING_GEV,
): RainSegment[] {
  const { width, height, origin, h } = geometry;
  if (stride < 9) throw new Error(`stride ${stride} cannot hold a track`);
  const count = Math.floor(tracks.length / stride);
  const length = (width + height) * 2;
  const segments: RainSegment[] = [];
  const every = Math.max(1, Math.ceil(count / Math.max(1, limit)));
  for (let index = 0; index < count; index += every) {
    const track = trackAt(tracks, stride, index);
    const [ox, oy] = track.origin;
    const [dx, dz] = track.direction;
    const x0 = (ox - origin[0]) / h;
    const y0 = height - (oy - origin[1]) / h;
    const px = (dx * length) / h;
    const py = (-dz * length) / h;
    if (px === 0 && py === 0) continue;
    const clipped = clipSegment(x0, y0, px, py, width, height);
    if (!clipped) continue;
    segments.push({
      x1: clipped[0],
      y1: clipped[1],
      x2: clipped[2],
      y2: clipped[3],
      brightness: Math.min(1, Math.max(0, track.energyGev / ceiling)),
    });
  }
  return segments;
}

export const ENERGY_CEILING_GEV = 20;

/**
 * Paints every track whose ray crosses the scene.
 *
 * Colour is energy: a muon that arrives with tens of GeV crossed the same rock as
 * a 3 GeV one would have died in, so brightness is a real quantity here rather
 * than decoration. The alpha stays partial so overlaid tracks accumulate into a
 * density instead of painting over each other.
 */
/**
 * How much of the sample to paint, and where to put it.
 *
 * `from`/`to` let the animated view draw the sample in batches into one buffer
 * instead of repainting every track on every frame: the work per frame is the
 * batch, not the whole sample.
 */
export interface RainRange {
  from?: number;
  to?: number;
  /** Buffer to paint into; a fresh one when omitted. */
  buffer?: Uint8ClampedArray<ArrayBuffer>;
}

export function paintRain(
  tracks: ArrayLike<number>,
  stride: number,
  geometry: RainGeometry,
  options: RainRange = {},
  ceiling = ENERGY_CEILING_GEV,
): { data: Uint8ClampedArray<ArrayBuffer>; drawn: number; skipped: number } {
  const { width, height, origin, h } = geometry;
  const data = options.buffer ?? new Uint8ClampedArray(width * height * 4);
  if (stride < 9) throw new Error(`stride ${stride} cannot hold a track`);
  const count = Math.floor(tracks.length / stride);
  const first = Math.max(0, Math.min(count, options.from ?? 0));
  const last = Math.max(first, Math.min(count, options.to ?? count));
  const length = (width + height) * 2;
  let drawn = 0;

  const plot = (px: number, py: number, r: number, g: number, b: number) => {
    if (px < 0 || py < 0 || px >= width || py >= height) return;
    const at = (Math.floor(py) * width + Math.floor(px)) * 4;
    data[at] = Math.max(data[at]!, r);
    data[at + 1] = Math.max(data[at + 1]!, g);
    data[at + 2] = Math.max(data[at + 2]!, b);
    data[at + 3] = 255;
  };

  for (let index = first; index < last; index += 1) {
    const track = trackAt(tracks, stride, index);
    const [ox, oy] = track.origin;
    const [dx, dz] = track.direction;
    // World metres → pixels. `y` is up in the scene and down on a canvas.
    const x0 = (ox - origin[0]) / h;
    const y0 = height - (oy - origin[1]) / h;
    const px = (dx * length) / h;
    const py = (-dz * length) / h;
    if (px === 0 && py === 0) continue;
    const clipped = clipSegment(x0, y0, px, py, width, height);
    if (!clipped) continue;
    drawn += 1;
    const brightness = Math.min(1, Math.max(0, track.energyGev / ceiling));
    const colour = [
      Math.round(60 + 120 * brightness),
      Math.round(150 + 100 * brightness),
      255,
    ] as const;
    // Bresenham over the clipped span, in pixel steps: `getImageData` reads what
    // was actually painted, and a one-pixel line has to exist to be read.
    const [sx, sy, ex, ey] = clipped;
    const steps = Math.ceil(Math.max(Math.abs(ex - sx), Math.abs(ey - sy)));
    for (let step = 0; step <= steps; step += 1) {
      const t = steps === 0 ? 0 : step / steps;
      plot(sx + (ex - sx) * t, sy + (ey - sy) * t, colour[0], colour[1], colour[2]);
    }
  }
  return { data, drawn, skipped: last - first - drawn };
}
