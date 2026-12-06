import assert from 'node:assert/strict';
import { test } from 'node:test';

import { clipSegment, paintRain, trackAt } from './rain.ts';

const geometry = { width: 32, height: 32, origin: [-4, -4] as [number, number], h: 0.5 };

/** Builds a packed track: det, x y z, dx dy dz, energy, opacity. */
const pack = (
  origin: [number, number, number],
  direction: [number, number, number],
  energy: number,
): Float32Array =>
  Float32Array.from([1, ...origin, ...direction, energy, 1800]);

test('a vertical track from below the scene is drawn across the canvas', () => {
  const tracks = pack([0.25, -9, 0], [0, 1, 0], 5);
  const { data, drawn, skipped } = paintRain(tracks, 9, geometry);
  assert.equal(drawn, 1);
  assert.equal(skipped, 0);
  let lit = 0;
  for (let index = 0; index < data.length; index += 4) {
    if (data[index + 3]! > 0) lit += 1;
  }
  // A vertical line through a 32-row canvas lights roughly one column.
  assert.ok(lit >= 30, `only ${lit} pixels painted`);
});

test('a track pointing away from the scene paints nothing', () => {
  const tracks = pack([0.25, -9, 0], [0, -1, 0], 5);
  const { drawn } = paintRain(tracks, 9, geometry);
  assert.equal(drawn, 0, 'the ray leaves the canvas immediately');
});

test('the clip keeps the visible part of a segment that starts outside', () => {
  const clipped = clipSegment(16, -20, 0, 100, 32, 32);
  assert.ok(clipped);
  const [, y0, , y1] = clipped;
  assert.ok(Math.abs(y0) < 1e-9 && Math.abs(y1 - 32) < 1e-9, `${y0} → ${y1}`);
  assert.equal(clipSegment(16, 16, 0, 5, 32, 32)?.slice(0, 2).join(','), '16,16');
  assert.equal(clipSegment(-10, -10, -1, -1, 32, 32), null);
});

test('brighter tracks mean higher energy', () => {
  const soft = paintRain(pack([0.25, -9, 0], [0, 1, 0], 2), 9, geometry);
  const hard = paintRain(pack([0.25, -9, 0], [0, 1, 0], 18), 9, geometry);
  const peak = (data: Uint8ClampedArray) => {
    let best = 0;
    for (let index = 0; index < data.length; index += 4) best = Math.max(best, data[index]!);
    return best;
  };
  assert.ok(
    peak(hard.data) > peak(soft.data),
    `a 18 GeV track should be brighter than a 2 GeV one (${peak(hard.data)} vs ${peak(soft.data)})`,
  );
});

test('the buffer is read with the stride the core reports', () => {
  const track = trackAt(Float32Array.from([2, 1, 2, 3, 0, 0, 1, 7.5, 1200]), 9, 0);
  assert.equal(track.det, 2);
  assert.deepEqual(track.origin, [1, 2, 3]);
  assert.deepEqual(track.direction, [0, 0, 1]);
  assert.equal(track.energyGev, 7.5);
  assert.equal(track.opacityGcm2, 1200);
  assert.throws(() => trackAt(new Float32Array(9), 9, 1), /past the/);
  assert.throws(() => paintRain(new Float32Array(9), 4, geometry), /stride 4/);
});
