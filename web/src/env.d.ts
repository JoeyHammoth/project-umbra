/**
 * The commit this bundle was built from, injected by `vite.config.ts`.
 *
 * `contentKey` mixes it into every cache key, so a result cached by one build is
 * never served by another. It is only absent under `node --test`, which has no
 * build; `bus.ts` falls back to a fixed word there.
 */
declare const __CACHE_BUILD__: string;
