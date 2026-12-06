import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import {
  moveDetector,
  paintCounts,
  paintObservatory,
  projector,
  sceneGeometry,
  viewBounds,
} from './schematic.ts';

const sceneJson = readFileSync(new URL('./scenes/default.json', import.meta.url), 'utf8');

test('moving the detector changes its x and nothing else', () => {
  const moved = JSON.parse(moveDetector(sceneJson, 1.5)) as {
    detectors: Array<{ pose: { p: number[] } }>;
    grid: { n: number[] };
    exposure_s: number;
  };
  const original = JSON.parse(sceneJson) as typeof moved;
  assert.equal(moved.detectors[0]!.pose.p[0], 1.5);
  assert.deepEqual(moved.detectors[0]!.pose.p.slice(1), original.detectors[0]!.pose.p.slice(1));
  assert.deepEqual(moved.grid, original.grid);
  assert.equal(moved.exposure_s, original.exposure_s);
  // A drag that returns to its start produces the caller's own document, which
  // is what keeps its content key (and so the worker's cached operator) stable —
  // and what stops the page rebuilding on mount for a scene that did not change.
  assert.equal(moveDetector(sceneJson, 0.25), sceneJson);
});

test('the geometry comes from the document, not from a constant', () => {
  const geometry = sceneGeometry(sceneJson);
  assert.equal(geometry.width, 32);
  assert.equal(geometry.height, 32);
  assert.equal(geometry.h, 0.5);
  assert.deepEqual(geometry.origin, [-8, -8]);
  assert.equal(geometry.bins, 32);
  assert.deepEqual(geometry.detector, [0.25, -9]);
});

test('the view contains the grid and the detector', () => {
  const geometry = sceneGeometry(sceneJson);
  const bounds = viewBounds(geometry);
  assert.ok(bounds.minX < geometry.origin[0]);
  assert.ok(bounds.maxX > geometry.origin[0] + geometry.width * geometry.h);
  assert.ok(bounds.minY < geometry.detector[1], 'the detector is off-grid, below it');
  assert.ok(bounds.maxY > geometry.origin[1] + geometry.height * geometry.h);
  const at = projector(bounds, 320, 296);
  const [px, py] = at(...geometry.detector);
  assert.ok(px > 0 && px < 320 && py > 0 && py < 296, `detector at ${px},${py}`);
});

test('the schematic paints the grid, the fan and the detector', () => {
  const painted = paintObservatory(sceneJson, 0.25);
  assert.equal(painted.data.length, painted.width * painted.height * 4);
  let lit = 0;
  for (let index = 3; index < painted.data.length; index += 4) {
    if (painted.data[index]! > 0) lit += 1;
  }
  assert.ok(lit > 500, `only ${lit} pixels painted`);
  assert.ok(painted.drawn >= 33, 'one line per bin plus the marker');

  // Moving the detector has to move the picture: a fan drawn from a constant
  // would pass the count above and be a lie.
  const moved = paintObservatory(sceneJson, 3.0);
  let differing = 0;
  for (let index = 0; index < painted.data.length; index += 1) {
    if (painted.data[index] !== moved.data[index]) differing += 1;
  }
  assert.ok(differing > 100, `moving the detector changed ${differing} bytes`);
});

test('the counts chart scales to its own peak and says what that is', () => {
  const painted = paintCounts(Uint32Array.from([10, 0, 20, 5]));
  assert.equal(painted.peak, 20);
  let lit = 0;
  for (let index = 3; index < painted.data.length; index += 4) {
    if (painted.data[index]! > 0) lit += 1;
  }
  assert.ok(lit > 0, 'some bar is drawn');
  const empty = paintCounts(Uint32Array.from([0, 0]));
  assert.equal(empty.peak, 0);
  let drawn = 0;
  for (let index = 3; index < empty.data.length; index += 4) drawn += empty.data[index]! > 0 ? 1 : 0;
  assert.equal(drawn, 0, 'no counts means no bars, not a flat line at the top');
});
