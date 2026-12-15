import assert from 'node:assert/strict';
import test from 'node:test';

import { SIMD_PROBE, supportsSimd } from './module.ts';

test('the SIMD probe is a valid wasm module on a SIMD-capable engine', () => {
  assert.equal(WebAssembly.validate(SIMD_PROBE), true, 'Node supports simd128 and must accept the probe');
  assert.equal(supportsSimd(), true);
});

test('a validator that refuses the probe selects the scalar module', () => {
  assert.equal(supportsSimd(() => false), false);
  let seen = 0;
  const bytes: BufferSource[] = [];
  const result = supportsSimd((input) => {
    seen += 1;
    bytes.push(input);
    return true;
  });
  assert.equal(result, true);
  assert.equal(seen, 1, 'the probe is validated once');
  assert.deepEqual(bytes[0], SIMD_PROBE, 'the validator receives the probe bytes');
});

test('a validator that throws is treated as no SIMD rather than a crash', () => {
  assert.equal(
    supportsSimd(() => {
      throw new Error('validate is unavailable');
    }),
    false,
  );
});
