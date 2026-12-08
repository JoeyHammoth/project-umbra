/**
 * The IndexedDB `CacheStore`: results that survive a reload.
 *
 * The bus is already content-keyed, so the cache is one map from a key to a
 * result. Storing it in IndexedDB rather than memory is what makes a rebuilt
 * page skip a 30-second operator assembly, and it is the store spec §4.4 asks
 * for.
 *
 * A result is stored by structured clone, which is the same algorithm the
 * worker boundary uses, so a transferred `Float32Array` round-trips as a typed
 * array and not as a plain object.
 *
 * # Failure policy
 *
 * A cache is an optimisation. A browser that refuses storage — private mode, a
 * revoked quota, a database held open by another tab — must degrade to
 * recomputation, not turn a working pipeline into an error. `get` therefore
 * returns `undefined` when the store cannot be read, and `set` resolves when it
 * cannot be written. The cost of a wrong guess here is a slow page, never a
 * wrong number.
 *
 * # Budget
 *
 * Storage is finite and the browser does not evict on our behalf: a page that
 * computes every scene the user tries would grow until a write failed. The store
 * therefore keeps at most `maxEntries` entries and `maxBytes` of estimated
 * payload, dropping the oldest writes first. A quota failure that still happens
 * clears the store and retries once, because the result the caller is waiting
 * for is worth more than the ones already cached.
 *
 * The age and size of every entry live in a second store rather than beside the
 * payload. Deciding what to drop only needs those numbers, and reading them out
 * of the payload store means deserialising every cached result — tens of
 * megabytes of typed array — after every write, on the thread that is trying to
 * paint the result the reader is waiting for. The two stores are written in one
 * transaction, so they cannot disagree about what is cached.
 *
 * # Reads
 *
 * A hit is answered from memory once this instance has read the store, and the
 * store is read whole: one `getAll` in one transaction returns every record a
 * chain could ask for. Asking per key instead costs a transaction, a request and
 * a trip through the structured-clone algorithm for every stage — ten of them
 * for one exposure round trip — while the store is bounded by `maxBytes`, so
 * reading all of it reads a budget rather than a history.
 */

import type { CacheStore, CachedResult } from './bus.ts';

const DB_NAME = 'umbra-compute';
const RESULTS = 'results';
const META = 'meta';
/**
 * v5 because the payload and its metadata are now separate stores: a v4 database
 * would answer a `meta` read with nothing and every entry would look weightless.
 * v4 added `eulerStderr` to `LEE_CALIB`; v3 added `meanEulerAtU0`; v2 records
 * carried their own key, age and size; v1 stored the bare result.
 */
const VERSION = 5;

/** How much the cache may hold before the oldest entries are dropped. */
export interface CacheBudget {
  /**
   * Entries kept at most. Defaults to 24.
   *
   * The page's pipeline writes 10 results per exposure and one more when the
   * reader asks for the sampled map, so two exposures' worth is 21 entries. A
   * budget that rounds down to one exposure makes moving the slider away and
   * back a re-run of the most expensive fit on the page; 24 holds both and
   * leaves room for a third partial one.
   */
  maxEntries?: number;
  /**
   * Estimated payload bytes kept at most. Defaults to 8 MiB.
   *
   * The shipped scene's two exposures are 19 results and **0.7 MiB**, its
   * largest record 0.54 MiB, so on a normal visit `maxEntries` is what binds
   * and this is the guard in front of a scene that is not normal: at 24
   * entries it still allows 340 KiB per result, about nine times the measured
   * average. It was 64 MiB, which no scene this page can build
   * approached — the size cap never fired, so a bug that cached one huge
   * buffer would have been the first thing to test it.
   */
  maxBytes?: number;
}

const DEFAULT_MAX_ENTRIES = 24;
const DEFAULT_MAX_BYTES = 8 * 1024 * 1024;

/** What eviction needs to know about an entry, without reading its payload. */
interface Meta {
  key: string;
  storedAt: number;
  bytes: number;
}

/**
 * Approximate structured-clone size of a value, in bytes.
 *
 * A budget needs a size and the platform exposes none: what a record costs is
 * its structured clone, which no browser reports. Typed arrays are counted
 * exactly — their payload dominates every real result — and numbers, strings and
 * container overhead are the obvious estimates. A value this does not model (a
 * `Date`, a `Map`) is charged its fixed overhead, which understates it rather
 * than failing.
 */
function byteLengthOf(value: unknown): number {
  if (value === null || value === undefined) return 8;
  if (typeof value === 'number' || typeof value === 'boolean') return 8;
  if (typeof value === 'string') return value.length * 2;
  if (ArrayBuffer.isView(value)) return value.byteLength + 16;
  if (value instanceof ArrayBuffer) return value.byteLength + 16;
  if (Array.isArray(value)) {
    return value.reduce<number>((total, entry) => total + byteLengthOf(entry), 16);
  }
  if (typeof value === 'object') {
    return Object.entries(value as Record<string, unknown>).reduce<number>(
      (total, [key, entry]) => total + key.length * 2 + byteLengthOf(entry),
      16,
    );
  }
  return 8;
}

export class IdbCache implements CacheStore {
  private readonly name: string;
  private readonly factory: IDBFactory | undefined;
  private readonly maxEntries: number;
  private readonly maxBytes: number;
  private database: Promise<IDBDatabase> | null = null;
  /**
   * What this instance has read from the store, keyed as the store is.
   *
   * `null` until the first read, which fetches every record at once. Writes
   * made after that are added here as they are committed, so a key the page has
   * already written is answered from the object it wrote rather than from a
   * clone of it, and an evicted key leaves both the store and the map.
   */
  private mirror: Map<string, CachedResult> | null = null;
  /** Monotonic write clock, so two writes in the same millisecond still order. */
  private clock = 0;

  /**
   * @param name Database name; distinct names are distinct caches.
   * @param factory The `indexedDB` global, injectable so a test can supply one.
   * @param budget How much to keep; the defaults are the browser's share of a
   *   page's storage, not of the device's disk.
   */
  constructor(name: string = DB_NAME, factory?: IDBFactory, budget: CacheBudget = {}) {
    this.name = name;
    this.factory = factory;
    this.maxEntries = Math.max(1, budget.maxEntries ?? DEFAULT_MAX_ENTRIES);
    this.maxBytes = Math.max(0, budget.maxBytes ?? DEFAULT_MAX_BYTES);
  }

  async get(key: string): Promise<CachedResult | undefined> {
    try {
      return (await this.load()).get(key);
    } catch {
      return undefined;
    }
  }

  async set(key: string, result: CachedResult): Promise<void> {
    const meta: Meta = { key, storedAt: this.stamp(), bytes: byteLengthOf(result) };
    try {
      await this.write(key, result, meta);
    } catch {
      // A full quota surfaces here first. The cache is disposable and the caller
      // is waiting on this result, so the store is cleared and the write retried
      // once; if that fails too, the task simply was not cached.
      try {
        await this.clear();
        await this.write(key, result, meta);
      } catch {
        return;
      }
    }
    // A write the map already holds needs no read back: this is the object the
    // caller just handed over.
    this.mirror?.set(key, result);
    try {
      await this.evict();
    } catch {
      // Size accounting is best effort: a record that was written stays written
      // even if the trim could not run.
    }
  }

  /** Closes the connection; a later call reopens it. */
  async close(): Promise<void> {
    const open = this.database;
    this.database = null;
    // A closed cache has read nothing; a later call reopens it and refills.
    this.mirror = null;
    if (open) {
      (await open.catch(() => null))?.close();
    }
  }

  private stamp(): number {
    this.clock = Math.max(Date.now(), this.clock + 1);
    return this.clock;
  }

  private write(key: string, result: CachedResult, meta: Meta): Promise<void> {
    return this.commit((results, index) => {
      results.put(result, key);
      index.put(meta, key);
    });
  }

  private clear(): Promise<void> {
    this.mirror = null;
    return this.commit((results, index) => {
      results.clear();
      index.clear();
    });
  }

  /**
   * Drops the oldest writes until the store fits its budget.
   *
   * Reads deliberately do not refresh an entry. Rewriting a record to move its
   * timestamp would copy a 60 MB result on the hot path of a *hit*, which costs
   * more than the eviction it would avoid; the keys are content hashes, so the
   * entries that are cheap to lose are also the ones no page is asking for.
   *
   * The scan reads the metadata store, not the payload store: what it needs is
   * each entry's age and size, and asking for that from the payloads means
   * deserialising every cached result after every write.
   */
  private async evict(): Promise<void> {
    const records = (await this.request('readonly', (_results, index) => index.getAll())) as Meta[];
    let bytes = records.reduce((total, record) => total + record.bytes, 0);
    if (records.length <= this.maxEntries && bytes <= this.maxBytes) return;
    const oldest = [...records].sort((one, two) => one.storedAt - two.storedAt);
    const victims: string[] = [];
    let remaining = records.length;
    for (const record of oldest) {
      if (remaining <= this.maxEntries && bytes <= this.maxBytes) break;
      victims.push(record.key);
      remaining -= 1;
      bytes -= record.bytes;
    }
    await this.deleteMany(victims);
  }

  private deleteMany(keys: string[]): Promise<void> {
    if (keys.length === 0) return Promise.resolve();
    for (const key of keys) this.mirror?.delete(key);
    return this.commit((results, index) => {
      for (const key of keys) {
        results.delete(key);
        index.delete(key);
      }
    });
  }

  private open(): Promise<IDBDatabase> {
    if (this.database) return this.database;
    const factory = this.factory ?? globalThis.indexedDB;
    if (!factory) return Promise.reject(new Error('indexedDB is unavailable'));
    this.database = new Promise<IDBDatabase>((resolve, reject) => {
      const request = factory.open(this.name, VERSION);
      request.onupgradeneeded = () => {
        const db = request.result;
        // v1 held bare results and v4 kept each record's age and size beside its
        // payload. The cache is disposable, so upgrading recreates the stores
        // rather than reading records it cannot account for.
        for (const store of [RESULTS, META]) {
          if (db.objectStoreNames.contains(store)) db.deleteObjectStore(store);
        }
        db.createObjectStore(RESULTS);
        db.createObjectStore(META);
      };
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error ?? new Error('indexedDB open failed'));
      request.onblocked = () =>
        reject(new Error('indexedDB open blocked by another connection'));
    });
    return this.database;
  }

  /** The whole store, read once. */
  private load(): Promise<Map<string, CachedResult>> {
    return this.mirror === null ? this.readAll() : Promise.resolve(this.mirror);
  }

  /**
   * Reads every record in one transaction.
   *
   * `getAll` and `getAllKeys` answer in ascending key order, so the two arrays
   * line up index for index. The payload store holds at most `maxBytes`, which
   * is why reading all of it is affordable and why the ten reads of a fully
   * cached round trip were worth replacing with this one.
   */
  private async readAll(): Promise<Map<string, CachedResult>> {
    const db = await this.open();
    const mirror = await new Promise<Map<string, CachedResult>>((resolve, reject) => {
      let keys: IDBRequest<IDBValidKey[]>;
      let results: IDBRequest<CachedResult[]>;
      let tx: IDBTransaction;
      try {
        tx = db.transaction([RESULTS, META], 'readonly');
        const store = tx.objectStore(RESULTS);
        keys = store.getAllKeys();
        results = store.getAll();
      } catch (error) {
        this.database = null;
        reject(error);
        return;
      }
      tx.onabort = () => reject(tx.error ?? new Error('indexedDB transaction aborted'));
      tx.oncomplete = () => {
        if (keys.result.length !== results.result.length) {
          // A store that disagrees with itself is not something to answer from:
          // a half-built map would turn a cache hit into a silent miss.
          reject(new Error('indexedDB returned keys and records of different lengths'));
          return;
        }
        const found = new Map<string, CachedResult>();
        keys.result.forEach((key, index) => found.set(String(key), results.result[index]!));
        resolve(found);
      };
    });
    this.mirror = mirror;
    return mirror;
  }

  /** Runs one request in its own transaction and resolves with its result. */
  private async request<T>(
    mode: IDBTransactionMode,
    op: (results: IDBObjectStore, meta: IDBObjectStore) => IDBRequest<T>,
  ): Promise<T> {
    const db = await this.open();
    return new Promise<T>((resolve, reject) => {
      let request: IDBRequest<T>;
      try {
        const tx = db.transaction([RESULTS, META], mode);
        request = op(tx.objectStore(RESULTS), tx.objectStore(META));
        tx.onabort = () => reject(tx.error ?? new Error('indexedDB transaction aborted'));
      } catch (error) {
        // A connection closed under us is not recoverable in place; forget it so
        // the next call reopens.
        this.database = null;
        reject(error);
        return;
      }
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error ?? new Error('indexedDB request failed'));
    });
  }

  /**
   * Writes to both stores in one transaction and resolves when it commits.
   *
   * One transaction is the point: a payload with no metadata would be invisible
   * to eviction and would sit in the store until the quota failed.
   */
  private async commit(
    work: (results: IDBObjectStore, meta: IDBObjectStore) => void,
  ): Promise<void> {
    const db = await this.open();
    await new Promise<void>((resolve, reject) => {
      let tx: IDBTransaction;
      try {
        tx = db.transaction([RESULTS, META], 'readwrite');
        work(tx.objectStore(RESULTS), tx.objectStore(META));
      } catch (error) {
        this.database = null;
        reject(error);
        return;
      }
      tx.oncomplete = () => resolve();
      tx.onabort = () => reject(tx.error ?? new Error('indexedDB transaction aborted'));
      tx.onerror = () => reject(tx.error ?? new Error('indexedDB write failed'));
    });
  }
}
