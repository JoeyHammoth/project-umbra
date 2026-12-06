import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { decodeShare, encodeShare } from './share.ts';

const scene = readFileSync(new URL('./scenes/default.json', import.meta.url), 'utf8');

test('a link round-trips the scene document byte-for-byte', () => {
  const state = { scene, exposure: 3600 };
  const hash = encodeShare(state);
  assert.ok(hash.startsWith('#s='), `not a share fragment: ${hash.slice(0, 8)}`);
  const decoded = decodeShare(hash);
  assert.ok(decoded, 'the fragment did not decode');
  // The document is the thing the Rust loader parses: any re-serialisation
  // would change whitespace or key order and make the link a second scene.
  assert.equal(decoded.scene, scene);
  assert.equal(decoded.exposure, 3600);
});

test('a fragment survives the characters base64url rewrites', () => {
  const state = { scene, exposure: 0 };
  const hash = encodeShare(state);
  // Only the base64url alphabet, so the fragment needs no escaping when it is
  // pasted into a chat window or a Markdown link.
  assert.match(hash, /^#s=[A-Za-z0-9_-]+$/, `the fragment is not base64url: ${hash}`);
  assert.equal(decodeShare(hash)?.exposure, 0);
});

test('anything that is not ours opens the default scene', () => {
  for (const hash of [
    '',
    '#',
    '#s=',
    '#other=1',
    '#s=not-base64!!',
    '#s=eyJ2IjoyLCJzY2VuZSI6IiIsImV4cG9zdXJlIjoxfQ', // version 2
    '#s=eyJ2IjoxLCJzY2VuZSI6IiIsImV4cG9zdXJlIjoxfQ', // not a scene document
  ]) {
    assert.equal(decodeShare(hash), null, `accepted ${hash}`);
  }
});

test('an exposure that cannot be reproduced is rejected', () => {
  const encodeRaw = (value: unknown) =>
    // The encoder's own rules are not under test here; this builds the payload
    // a broken link could contain.
    `#s=${Buffer.from(JSON.stringify(value)).toString('base64url')}`;
  assert.equal(decodeShare(encodeRaw({ v: 1, scene, exposure: -1 })), null);
  assert.equal(decodeShare(encodeRaw({ v: 1, scene, exposure: '3600' })), null);
  assert.equal(decodeShare(encodeRaw({ v: 1, scene: 7, exposure: 3600 })), null);
});
