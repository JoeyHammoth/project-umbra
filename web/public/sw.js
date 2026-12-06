/**
 * The offline half of "same URL, same universe" (spec §1.5).
 *
 * A first visit fetches the shell, the module graph and the wasm core; after
 * that the app is a few megabytes that never change under the same URL. This
 * keeps them: navigations go to the network first so a deploy is picked up, and
 * everything else is cache-first because a hashed asset's bytes cannot change
 * without its name changing.
 *
 * Deliberately not a precache list. The asset names carry a content hash that
 * only the build knows, so a list here would be a second copy of the bundle
 * graph and would drift. Runtime caching means the first visit teaches the cache
 * what the page actually loads, and a missing entry degrades to the network
 * rather than to a 404 from a stale manifest.
 *
 * `CACHE` is versioned: bump it when a change must invalidate old entries,
 * because an existing client keeps serving its cached shell otherwise.
 */

const CACHE = 'umbra-v1';

self.addEventListener('install', () => {
  // A new worker takes over without waiting for every tab to close: the assets
  // it serves are content-addressed, so there is no half-updated document.
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      const names = await caches.keys();
      await Promise.all(
        names.filter((name) => name !== CACHE).map((name) => caches.delete(name)),
      );
      await self.clients.claim();
    })(),
  );
});

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;

  if (request.mode === 'navigate') {
    // Network first, so a deployment is never hidden behind a cached document;
    // the cache answers when there is no network at all.
    event.respondWith(
      (async () => {
        const cache = await caches.open(CACHE);
        try {
          const fresh = await fetch(request);
          if (fresh.ok) await cache.put(request, fresh.clone());
          return fresh;
        } catch {
          return (
            (await cache.match(request)) ??
            (await cache.match(new URL('./', self.registration.scope))) ??
            Response.error()
          );
        }
      })(),
    );
    return;
  }

  event.respondWith(
    (async () => {
      const cache = await caches.open(CACHE);
      const cached = await cache.match(request);
      if (cached) return cached;
      const response = await fetch(request);
      // Only successful, same-origin responses are stored: an opaque or error
      // response cached here would be served forever as if it were the asset.
      if (response.ok) await cache.put(request, response.clone());
      return response;
    })(),
  );
});
