import 'fake-indexeddb/auto';

import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { CachedResult } from './bus.ts';
import { IdbCache } from './cache.ts';

/** A fresh database name per test: IndexedDB is global and shared across files. */
const name = () => `umbra-cache-test-${crypto.randomUUID()}`;

test('a result survives a new connection, which is what a reload is', async () => {
  const db = name();
  const lambda = new Float32Array([1.5, 2.5, 3.5]);
  const result: CachedResult = { ok: true, result: { lambda } };

  const first = new IdbCache(db);
  await first.set('EXPECTED/v1', result);
  await first.close();

  // A new instance stands in for the page after a reload: nothing but the
  // database itself is carried over.
  const second = new IdbCache(db);
  const cached = await second.get('EXPECTED/v1');
  assert.ok(cached, 'the entry must be there after reconnecting');
  const stored = (cached.result as { lambda: Float32Array }).lambda;
  assert.ok(stored instanceof Float32Array, 'structured clone keeps the type');
  assert.deepEqual([...stored], [1.5, 2.5, 3.5]);
  await second.close();
});

test('a key that was never written is a miss, not an error', async () => {
  const cache = new IdbCache(name());
  assert.equal(await cache.get('BUILD_SYSTEM/nope'), undefined);
  await cache.close();
});

test('writing a key twice keeps the later result', async () => {
  const cache = new IdbCache(name());
  await cache.set('k', { ok: true, result: { nnz: 1 } });
  await cache.set('k', { ok: true, result: { nnz: 2 } });
  assert.deepEqual((await cache.get('k'))?.result, { nnz: 2 });
  await cache.close();
});

test('separate database names do not see each other', async () => {
  const one = new IdbCache(name());
  const two = new IdbCache(name());
  await one.set('shared-key', { ok: true, result: { from: 1 } });
  assert.equal(await two.get('shared-key'), undefined);
  await one.close();
  await two.close();
});

test('a missing store degrades to a miss instead of failing the task', async () => {
  // The factory throwing is what private-mode browsers do; the bus must still
  // compute, so the cache refuses quietly.
  const broken = {
    open() {
      throw new Error('storage is disabled in this context');
    },
  } as unknown as IDBFactory;
  const cache = new IdbCache(name(), broken);
  assert.equal(await cache.get('k'), undefined);
  await cache.set('k', { ok: true, result: null });
});

test('the budget drops the oldest writes and keeps the newest', async () => {
  const cache = new IdbCache(name(), undefined, { maxEntries: 2 });
  await cache.set('a', { ok: true, result: { from: 'a' } });
  await cache.set('b', { ok: true, result: { from: 'b' } });
  await cache.set('c', { ok: true, result: { from: 'c' } });

  assert.equal(await cache.get('a'), undefined, 'the oldest entry is the one dropped');
  assert.deepEqual((await cache.get('b'))?.result, { from: 'b' });
  assert.deepEqual((await cache.get('c'))?.result, { from: 'c' });
  await cache.close();
});

test('the byte budget evicts by size, not only by count', async () => {
  // Two 1 KiB results against a 1.5 KiB budget: keeping both would cost twice
  // what the budget allows, so the earlier one goes.
  const cache = new IdbCache(name(), undefined, { maxEntries: 10, maxBytes: 1500 });
  await cache.set('first', { ok: true, result: { lambda: new Float32Array(256) } });
  await cache.set('second', { ok: true, result: { lambda: new Float32Array(256) } });

  assert.equal(await cache.get('first'), undefined);
  assert.ok(await cache.get('second'), 'the newer result is the one kept');
  await cache.close();
});

test('rewriting a key makes it the newest, so it survives the next eviction', async () => {
  const cache = new IdbCache(name(), undefined, { maxEntries: 2 });
  await cache.set('a', { ok: true, result: { generation: 1 } });
  await cache.set('b', { ok: true, result: { generation: 1 } });
  await cache.set('a', { ok: true, result: { generation: 2 } });
  await cache.set('c', { ok: true, result: { generation: 1 } });

  assert.deepEqual((await cache.get('a'))?.result, { generation: 2 });
  assert.equal(await cache.get('b'), undefined, 'the untouched entry is older');
  await cache.close();
});

test('a read does not refresh an entry, and the test says so', async () => {
  // Refreshing on a hit would rewrite the record, copying the whole result; the
  // policy is oldest-write-first and this pins it rather than leaving it implied.
  const cache = new IdbCache(name(), undefined, { maxEntries: 2 });
  await cache.set('a', { ok: true, result: { from: 'a' } });
  await cache.set('b', { ok: true, result: { from: 'b' } });
  assert.ok(await cache.get('a'));
  await cache.set('c', { ok: true, result: { from: 'c' } });

  assert.equal(await cache.get('a'), undefined);
  await cache.close();
});

test('the default budget holds two exposures, which is what makes a return a hit', async () => {
  // The pipeline writes ten results per exposure and the sampled map adds one,
  // so two exposures rest on the slider are 21 entries. A budget below that
  // makes moving the slider away and back re-run the most expensive fit on the
  // page, which is what the default had been doing.
  const db = name();
  const cache = new IdbCache(db);
  for (let index = 0; index < 21; index += 1) {
    await cache.set(`stage-${index}`, { ok: true, result: { index } });
  }

  for (let index = 0; index < 21; index += 1) {
    assert.ok(await cache.get(`stage-${index}`), `entry ${index} was evicted`);
  }
  await cache.close();
});

test('evicting a result drops its metadata, so the store cannot drift', async () => {
  const db = name();
  const cache = new IdbCache(db, undefined, { maxEntries: 2 });
  await cache.set('a', { ok: true, result: { from: 'a' } });
  await cache.set('b', { ok: true, result: { from: 'b' } });
  await cache.set('c', { ok: true, result: { from: 'c' } });
  await cache.close();

  // Counted through the browser's own store, not through the class: metadata
  // left behind for an evicted payload would keep a size on the books that no
  // result accounts for, and the next trim would drop a live entry for it.
  const opened = indexedDB.open(db);
  const counts = await new Promise<Record<string, number>>((resolve, reject) => {
    opened.onerror = () => reject(opened.error);
    opened.onsuccess = () => {
      const database = opened.result;
      const tx = database.transaction(['results', 'meta'], 'readonly');
      const results = tx.objectStore('results').count();
      const meta = tx.objectStore('meta').count();
      tx.oncomplete = () => resolve({ results: results.result, meta: meta.result });
      tx.onerror = () => reject(tx.error);
      database.close();
    };
  });

  assert.equal(counts.results, 2);
  assert.equal(counts.meta, 2, 'one metadata record per cached result, no more');
});

test('the default byte budget trims a scene far larger than the one measured', async () => {
  // The shipped scene's two exposures are 19 results and 0.7 MiB, so the entry
  // count is what binds on a normal visit. The byte cap is the guard for a
  // scene that is not normal: twenty-four 400 KiB results are 9.4 MiB against
  // a default of 8 MiB, so the cap — not the entry count — has to drop the
  // oldest writes. A cap the page never approaches tests nothing.
  const cache = new IdbCache(name());
  for (let index = 0; index < 24; index += 1) {
    await cache.set(`big-${index}`, {
      ok: true,
      result: { field: new Float32Array(100 * 1024) },
    });
  }

  assert.equal(await cache.get('big-0'), undefined, 'the byte cap, not the count, evicted');
  assert.ok(await cache.get('big-23'), 'the newest result is kept');
  await cache.close();
});

test('the ten hits of a chain are one request, not ten', async () => {
  // A fully-hit return used to spend 0.9-1.2 s of its 1.4 s in ten `get`
  // requests, one per stage. Every record a chain can ask for is in the payload
  // store, and the store is bounded by the byte budget, so one `getAll` reads
  // the lot; a per-key read after that is the regression this pins.
  const db = name();
  const writer = new IdbCache(db);
  for (let index = 0; index < 10; index += 1) {
    await writer.set(`stage-${index}`, { ok: true, result: { index } });
  }
  await writer.close();

  const proto = IDBObjectStore.prototype as unknown as {
    get: (...args: unknown[]) => IDBRequest;
    getAll: (...args: unknown[]) => IDBRequest;
  };
  const { get, getAll } = proto;
  const calls: string[] = [];
  proto.get = function (...args: unknown[]) {
    calls.push('get');
    return get.apply(this, args);
  };
  proto.getAll = function (...args: unknown[]) {
    calls.push('getAll');
    return getAll.apply(this, args);
  };
  try {
    // A new instance has read nothing, which is the state the page is in when
    // it asks for the first exposure it did not just compute.
    const reader = new IdbCache(db);
    for (let index = 0; index < 10; index += 1) {
      assert.ok(await reader.get(`stage-${index}`), `stage ${index} was not read`);
    }
    await reader.close();
  } finally {
    proto.get = get;
    proto.getAll = getAll;
  }

  assert.deepEqual(
    calls.filter((call) => call === 'get'),
    [],
    'a hit must not cost a per-key request',
  );
  assert.equal(
    calls.filter((call) => call === 'getAll').length,
    1,
    'the whole store is read once, however many keys the chain asks for',
  );
});

test('a write after the store was read is answered from memory', async () => {
  // The mirror only covers what was in the store when it was read, so a later
  // write has to join it; otherwise a key this instance just committed would
  // read as a miss and re-run the task that produced it.
  const cache = new IdbCache(name());
  await cache.set('before', { ok: true, result: { from: 'before' } });
  assert.ok(await cache.get('before'), 'the first read fills the mirror');

  const proto = IDBObjectStore.prototype as unknown as { get: (...args: unknown[]) => IDBRequest };
  const original = proto.get;
  let reads = 0;
  proto.get = function (...args: unknown[]) {
    reads += 1;
    return original.apply(this, args);
  };
  try {
    await cache.set('after', { ok: true, result: { from: 'after' } });
    assert.deepEqual((await cache.get('after'))?.result, { from: 'after' });
  } finally {
    proto.get = original;
  }
  assert.equal(reads, 0, 'a write the map holds needs no read back');
  await cache.close();
});

test('an evicted entry is gone from memory as well as from the store', async () => {
  // Otherwise the map would keep answering for a record the budget dropped, and
  // the memory the budget exists to bound would grow with the session.
  const cache = new IdbCache(name(), undefined, { maxEntries: 2 });
  await cache.set('a', { ok: true, result: { from: 'a' } });
  await cache.set('b', { ok: true, result: { from: 'b' } });
  assert.ok(await cache.get('a'), 'reading fills the mirror with a and b');
  await cache.set('c', { ok: true, result: { from: 'c' } });

  assert.equal(await cache.get('a'), undefined, 'the evicted entry left the map too');
  assert.ok(await cache.get('c'));
  await cache.close();
});

test('a budget too small to hold anything empties the store instead of failing', async () => {
  const cache = new IdbCache(name(), undefined, { maxEntries: 4, maxBytes: 0 });
  await cache.set('k', { ok: true, result: { lambda: new Float32Array(4) } });
  assert.equal(await cache.get('k'), undefined, 'nothing fits in a zero-byte budget');
  await cache.close();
});
