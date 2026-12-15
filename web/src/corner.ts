/**
 * The A7 ellipse posterior as geometry.
 *
 * An ensemble chain arrives as nine floats per draw: centre `x y z`, semi-axes
 * `a b c`, angles. A corner plot shows the parameters that actually moved; a
 * column the prior fixes — the out-of-plane centre and semi-axis on the 2-D
 * slice — would otherwise be a degenerate panel with no span. The arithmetic
 * lives here so it is tested without a renderer, and the component only places
 * marks.
 */

/** Labels in the order `umbra-wasm` lays the nine floats out. */
export const CORNER_LABELS = [
  'centre x (m)',
  'centre y (m)',
  'centre z (m)',
  'semi-axis a (m)',
  'semi-axis b (m)',
  'semi-axis c (m)',
  'angle 1 (rad)',
  'angle 2 (rad)',
  'angle 3 (rad)',
] as const;

/** Floats per MCMC draw: centre, semi-axes, angles. */
export const PARAMS_PER_SAMPLE = 9;

export interface CornerVariable {
  /** Column in the nine-float sample record. */
  index: number;
  label: string;
  values: number[];
  min: number;
  max: number;
}

/**
 * The parameters that vary across the chain, in record order.
 *
 * A column with no spread is dropped rather than drawn as a single vertical
 * line: on this 2-D scene the z centre and z semi-axis are fixed by the prior,
 * and a panel for them would claim the posterior constrained them. Non-finite
 * columns are dropped too. At most `maxVariables` are kept so the matrix stays
 * legible.
 */
export function cornerVariables(
  samples: ArrayLike<number>,
  maxVariables = 6,
): CornerVariable[] {
  const count = Math.floor(samples.length / PARAMS_PER_SAMPLE);
  if (count === 0) return [];
  const variables: CornerVariable[] = [];
  for (let index = 0; index < PARAMS_PER_SAMPLE && variables.length < maxVariables; index += 1) {
    const values: number[] = [];
    let min = Number.POSITIVE_INFINITY;
    let max = Number.NEGATIVE_INFINITY;
    let finite = true;
    for (let row = 0; row < count; row += 1) {
      const value = samples[row * PARAMS_PER_SAMPLE + index] ?? Number.NaN;
      if (!Number.isFinite(value)) {
        finite = false;
        break;
      }
      values.push(value);
      if (value < min) min = value;
      if (value > max) max = value;
    }
    if (!finite || values.length === 0 || max - min <= 1e-9) continue;
    variables.push({
      index,
      label: CORNER_LABELS[index] ?? `parameter ${index}`,
      values,
      min,
      max,
    });
  }
  return variables;
}

export interface HistogramBin {
  x0: number;
  x1: number;
  count: number;
}

/** Equal-width histogram over the finite values; an empty list draws nothing. */
export function histogram(values: readonly number[], bins = 20): HistogramBin[] {
  if (values.length === 0 || bins <= 0) return [];
  let min = Number.POSITIVE_INFINITY;
  let max = Number.NEGATIVE_INFINITY;
  for (const value of values) {
    if (!Number.isFinite(value)) continue;
    if (value < min) min = value;
    if (value > max) max = value;
  }
  if (!Number.isFinite(min) || !Number.isFinite(max)) return [];
  if (!(max > min)) {
    return [{ x0: min, x1: max, count: values.filter((value) => value === min).length }];
  }
  const width = (max - min) / bins;
  const out: HistogramBin[] = Array.from({ length: bins }, (_, index) => ({
    x0: min + index * width,
    x1: min + (index + 1) * width,
    count: 0,
  }));
  for (const value of values) {
    if (!Number.isFinite(value)) continue;
    const slot = Math.min(bins - 1, Math.max(0, Math.floor((value - min) / width)));
    out[slot]!.count += 1;
  }
  return out;
}

export interface ScatterPoint {
  x: number;
  y: number;
}

/**
 * Pairwise points, thinned deterministically to at most `limit`.
 *
 * The chain has thousands of draws and a scatter matrix has up to fifteen
 * panels; drawing every pair would put tens of thousands of nodes in the DOM.
 * The stride keeps the shape of the cloud — the statistics stay on the full
 * chain, as the spec asks — and is a pure function of the inputs, so two renders
 * draw the same points.
 */
export function scatterPoints(
  xs: readonly number[],
  ys: readonly number[],
  limit = 400,
): ScatterPoint[] {
  const count = Math.min(xs.length, ys.length);
  if (count === 0 || limit <= 0) return [];
  if (count <= limit) {
    return Array.from({ length: count }, (_, index) => ({
      x: xs[index]!,
      y: ys[index]!,
    }));
  }
  const step = count / limit;
  return Array.from({ length: limit }, (_, slot) => {
    const index = Math.floor(slot * step);
    return { x: xs[index]!, y: ys[index]! };
  });
}
