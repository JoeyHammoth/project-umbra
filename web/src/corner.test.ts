import assert from 'node:assert/strict';
import test from 'node:test';

import {
  CORNER_LABELS,
  cornerVariables,
  histogram,
  scatterPoints,
} from './corner.ts';

const draw = (centre: number[], semi: number[], angles: number[] = [0, 0, 0]) => [
  ...centre,
  ...semi,
  ...angles,
];

test('a corner plot keeps only parameters the chain moved', () => {
  const samples = new Float32Array([
    ...draw([1, -1, 0], [0.5, 0.4, 1]),
    ...draw([2, 0, 0], [0.7, 0.6, 1]),
    ...draw([3, 1, 0], [0.9, 0.8, 1]),
  ]);
  const variables = cornerVariables(samples);
  assert.deepEqual(
    variables.map((variable) => variable.index),
    [0, 1, 3, 4],
    'fixed z centre, z semi-axis and the zero angles are dropped',
  );
  assert.equal(variables[0]!.label, CORNER_LABELS[0]);
  assert.deepEqual(variables[0]!.values, [1, 2, 3]);
  assert.equal(variables[0]!.min, 1);
  assert.equal(variables[0]!.max, 3);
});

test('an empty or constant chain draws no corner panels', () => {
  assert.deepEqual(cornerVariables(new Float32Array()), []);
  const fixed = new Float32Array([1, 2, 0, 0.5, 0.5, 1, 0, 0, 0, 1, 2, 0, 0.5, 0.5, 1, 0, 0, 0]);
  assert.deepEqual(cornerVariables(fixed), [], 'a chain where nothing moved has no corner plot');
});

test('a corner plot takes at most the requested number of parameters', () => {
  const rows: number[] = [];
  for (let row = 0; row < 20; row += 1) {
    rows.push(...draw([row, row * 2, row], [0.5 + row * 0.01, 0.4 + row * 0.01, 1 + row * 0.01], [row * 0.1, row * 0.2, row * 0.3]));
  }
  const variables = cornerVariables(new Float32Array(rows), 3);
  assert.equal(variables.length, 3);
  assert.deepEqual(
    variables.map((variable) => variable.index),
    [0, 1, 2],
  );
});

test('a histogram counts every finite draw and puts all of them in the bins', () => {
  const values = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
  const bins = histogram(values, 5);
  assert.equal(bins.length, 5);
  assert.equal(
    bins.reduce((sum, bin) => sum + bin.count, 0),
    values.length,
    'no draw falls between bins',
  );
  assert.equal(bins[0]!.count, 2);
  assert.equal(bins[4]!.count, 2);
  assert.equal(bins[0]!.x0, 0);
  assert.equal(bins[4]!.x1, 9);
});

test('a constant histogram is one bin and an empty one is no bins', () => {
  const flat = histogram([2, 2, 2], 10);
  assert.equal(flat.length, 1);
  assert.equal(flat[0]!.count, 3);
  assert.deepEqual(histogram([], 10), []);
  assert.deepEqual(histogram([Number.NaN], 10), []);
});

test('the pairwise scatter is thinned to its limit but keeps every point for a short chain', () => {
  const xs = Array.from({ length: 1000 }, (_, index) => index);
  const ys = Array.from({ length: 1000 }, (_, index) => index * 2);
  const all = scatterPoints([1, 2, 3], [4, 5, 6]);
  assert.deepEqual(all, [
    { x: 1, y: 4 },
    { x: 2, y: 5 },
    { x: 3, y: 6 },
  ]);
  const thin = scatterPoints(xs, ys, 100);
  assert.equal(thin.length, 100);
  assert.deepEqual(thin[0], { x: 0, y: 0 });
  assert.ok(thin.every((point) => point.y === point.x * 2), 'thinning never pairs a point with another row');
  assert.deepEqual(scatterPoints(xs, ys, 100), thin, 'the stride is deterministic');
  assert.deepEqual(scatterPoints([], [], 100), []);
});
