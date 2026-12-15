import assert from 'node:assert/strict';
import test from 'node:test';

import { chooseRenderer, fallbackNotice } from './renderer.ts';

test('the renderer ladder prefers WebGPU and then degrades in order', () => {
  assert.equal(chooseRenderer({ webgpu: true, webgl2: true, canvas2d: true }), 'webgpu');
  assert.equal(chooseRenderer({ webgpu: false, webgl2: true, canvas2d: true }), 'webgl2');
  assert.equal(chooseRenderer({ webgpu: false, webgl2: false, canvas2d: true }), 'canvas2d');
  assert.equal(chooseRenderer({ webgpu: false, webgl2: false, canvas2d: false }), 'static');
});

test('only the primary renderer carries no fallback notice', () => {
  assert.equal(fallbackNotice('webgpu'), null);
  for (const kind of ['webgl2', 'canvas2d', 'static'] as const) {
    const notice = fallbackNotice(kind);
    assert.ok(notice, `${kind} must say it is a fallback`);
    assert.match(notice, /fallback|static lines/i);
  }
  assert.match(fallbackNotice('webgl2')!, /WebGL2/);
  assert.match(fallbackNotice('canvas2d')!, /2D/);
  assert.match(fallbackNotice('static')!, /static/);
});
