import { execFileSync } from 'node:child_process';

import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

/**
 * The commit this bundle is built from.
 *
 * It is compiled into `__CACHE_BUILD__` and mixed into every content key, so a
 * page that reloads after a deploy starts from an empty cache instead of being
 * answered by the previous build's results. A cache miss costs a chain; a stale
 * hit would publish a number the shipped code did not compute.
 */
function buildId(): string {
  const fromCi = process.env.GITHUB_SHA ?? process.env.CF_PAGES_COMMIT_SHA;
  if (fromCi) return fromCi.slice(0, 12);
  try {
    return execFileSync('git', ['rev-parse', '--short=12', 'HEAD'], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
  } catch {
    return 'dev';
  }
}

// Project-site base path: served from https://<user>.github.io/project-umbra/.
// Cloudflare Pages deployments override this with UMBRA_BASE=/.
export default defineConfig({
  base: process.env.UMBRA_BASE ?? '/project-umbra/',
  define: { __CACHE_BUILD__: JSON.stringify(buildId()) },
  plugins: [react()],
  build: {
    target: 'es2022',
    sourcemap: true,
  },
  worker: {
    format: 'es',
  },
});
