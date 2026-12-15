#!/usr/bin/env node
/**
 * Browser proof for the compute boundary.
 *
 * Loads the built app in headless Chrome, waits for `BUILD_SYSTEM` to come back
 * from the worker, and fails on anything else. `chrome --dump-dom` cannot do
 * this: it snapshots the page once timers run out, which is before a module
 * worker has fetched and instantiated the `.wasm`.
 *
 * Usage:
 *   npm run build && npm run check:browser
 *   CHROME_PATH=/path/to/chrome node scripts/check-browser.mjs [url]
 *
 * With a `url` argument no server is started: the check points at one already
 * running. Without it the script serves `dist/` itself, so CI needs one step
 * and no background process.
 */

import { spawn, spawnSync } from 'node:child_process';
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const webRoot = path.resolve(import.meta.dirname, '..');
const explicitUrl = process.argv[2];
const previewPort = Number(process.env.PREVIEW_PORT ?? 4174);
const url = explicitUrl ?? `http://127.0.0.1:${previewPort}/project-umbra/`;
/**
 * Chrome's own stderr, kept whole so a launch that never listens says why.
 *
 * Unlike `logLines`, this is not filtered: the DevTools endpoint Chrome picks is
 * one of these lines, and it is the only reliable statement of where the browser
 * is listening.
 */
const launchLog = [];
const profile = mkdtempSync(path.join(tmpdir(), 'umbra-chrome-'));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * The numbers this build must produce, pinned rather than matched by shape.
 *
 * A shape-only check passes on a density that lost its transfer, a simulation at
 * the wrong exposure or a reconstruction of the wrong voxel count, because every
 * one of those still prints a plausible looking line. When the physics or the
 * default scene changes on purpose, these move in the same commit — which is
 * where the change has to be stated anyway.
 */
const EXPECTED = {
  rays: 32,
  voxels: 1024,
  nnz: 1280,
  lambda: 32,
  counts: 32,
  events: 50074,
  density: 1024,
  steps: 20,
  // The scan holds the scene itself as H0, and the counts were drawn from it, so
  // the honest result is no detection. Pinning that null is stronger than
  // pinning a discovery: a scan that started reporting 20σ on its own data would
  // fail here, and so would one that silently returned zeros.
  peakZ: 1.66,
  voxel: 529,
  peakAlpha: 1.0,
  // One per completed stage: BUILD_SYSTEM, EXPECTED, SIMULATE, RECON,
  // UNCERTAINTY, SCAN, SPRT, MCMC, LEE_CALIB, EVENT_MC.
  records: 10,
  /** Toys the page's look-elsewhere calibration runs; see `LEE_TOYS` in App. */
  leeToys: 200,
  // Every voxel of a 32 x 32 grid carries a value, so every pixel is painted.
  // Fewer means part of the field never reached the canvas. "Lit" is a non-zero
  // red channel, which the heatmap's own first stop guarantees for any density
  // above zero (it starts at 16, not 0) while zero stays black.
  litVoxels: 1024,
};

/** The status line, with every number captured so it can be compared. */
const STATUS =
  /^Assembled (\d+) rays × (\d+) voxels, (\d+) non-zero path lengths · λ Float32Array\((\d+)\) · counts Uint32Array\((\d+)\), (\d+) events · ρ Float32Array\((\d+)\) after (\d+) steps, objective (-?[\d.]+(?:e[+-]?\d+)?) · Z peak (-?[\d.]+) at voxel (\d+) \(α̂ (-?[\d.]+)\) · cached in indexeddb$/;

/** `CHROME_PATH`, or the first Chrome-like binary on this machine's PATH. */
function resolveChrome() {
  const candidates = [
    process.env.CHROME_PATH,
    'google-chrome',
    'chromium',
    'chromium-browser',
    'chrome',
  ].filter(Boolean);
  for (const candidate of candidates) {
    if (spawnSync(candidate, ['--version'], { stdio: 'ignore' }).status === 0) return candidate;
  }
  throw new Error(
    `no Chrome found; set CHROME_PATH (tried: ${candidates.join(', ')})`,
  );
}

/**
 * Serves `dist/` for the duration of the run and resolves once it answers.
 * Returns a stop function; `strictPort` makes a busy port an error instead of
 * a silent move to another one, which would leave the check on the wrong page.
 */
async function startPreview() {
  if (!existsSync(path.join(webRoot, 'dist', 'index.html'))) {
    throw new Error('dist/ is missing; run `npm run build` first');
  }
  // The vite bin runs in this process, so killing it stops the server.
  const server = spawn(
    process.execPath,
    [
      path.join(webRoot, 'node_modules', 'vite', 'bin', 'vite.js'),
      'preview',
      // Explicit IPv4: left to itself vite binds `localhost`, which on a dual
      // stack host can mean `::1` only, and 127.0.0.1 then refuses.
      '--host',
      '127.0.0.1',
      '--port',
      String(previewPort),
      '--strictPort',
    ],
    { cwd: webRoot, stdio: ['ignore', 'ignore', 'pipe'] },
  );
  let stderr = '';
  server.stderr.on('data', (chunk) => {
    stderr += chunk;
  });
  const stop = () => {
    server.kill();
    // Detach the killed server from the event loop: the check is over either
    // way, and waiting on a process the OS has already reaped is how a one-shot
    // harness ends up hanging after printing its result.
    server.unref();
  };
  for (let attempt = 0; attempt < 150; attempt += 1) {
    if (server.exitCode !== null) {
      throw new Error(`the preview server exited (${server.exitCode}):\n${stderr}`);
    }
    try {
      if ((await fetch(url)).ok) return stop;
    } catch {
      // Not listening yet.
    }
    await sleep(200);
  }
  stop();
  throw new Error(`the preview server never answered ${url}\n${stderr}`);
}

/** Console output from the page and from Chrome itself, for a failed run. */
const diagnostics = (client, logLines) =>
  [...client.consoleLines, ...logLines].map((line) => `  console: ${line}`).join('\n') ||
  '  (no console output)';

/**
 * The DevTools endpoint Chrome reports, whatever port it bound.
 *
 * Read from the log rather than assumed: a port another browser instance
 * half-holds makes Chrome bind `[::1]` or fall back, and a check that hard-codes
 * `127.0.0.1:9222` then reports "no page target" while the browser is running
 * perfectly. `--remote-debugging-port=0` lets the browser choose, so a stale
 * socket cannot decide whether this check passes.
 */
async function devtoolsUrl() {
  for (let attempt = 0; attempt < 200; attempt += 1) {
    const line = launchLog.find((entry) => entry.startsWith('DevTools listening on '));
    if (line) return line.slice('DevTools listening on '.length).trim();
    await sleep(100);
  }
  throw new Error(
    `Chrome never printed a DevTools endpoint\n${launchLog.slice(-10).join('\n')}`,
  );
}

/** The page target Chrome opens at startup. */
async function pageTarget(devtools) {
  const { host } = new URL(devtools);
  for (let attempt = 0; attempt < 100; attempt += 1) {
    try {
      const targets = await (await fetch(`http://${host}/json/list`)).json();
      const page = targets.find((target) => target.type === 'page');
      if (page) return page;
    } catch {
      // Chrome is not serving its target list yet.
    }
    await sleep(200);
  }
  throw new Error(
    `Chrome never exposed a page target\n${launchLog.slice(-10).join('\n')}`,
  );
}

/** A minimal CDP client over Node's built-in WebSocket. */
function connect(wsUrl) {
  const socket = new WebSocket(wsUrl);
  const pending = new Map();
  const consoleLines = [];
  let nextId = 0;

  socket.addEventListener('message', (event) => {
    const message = JSON.parse(event.data);
    if (message.id && pending.has(message.id)) {
      pending.get(message.id)(message);
      pending.delete(message.id);
      return;
    }
    if (message.method === 'Runtime.consoleAPICalled' && message.params.type === 'error') {
      consoleLines.push(
        message.params.args
          .map((arg) => arg.value ?? arg.description ?? '')
          .join(' '),
      );
    }
    if (message.method === 'Runtime.exceptionThrown') {
      consoleLines.push(message.params.exceptionDetails.text);
    }
  });

  const send = (method, params = {}) =>
    new Promise((resolve) => {
      const id = (nextId += 1);
      pending.set(id, resolve);
      socket.send(JSON.stringify({ id, method, params }));
    });

  const open = new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve);
    socket.addEventListener('error', () => reject(new Error('CDP socket failed')));
  });

  return { send, open, consoleLines, close: () => socket.close() };
}

async function main() {
  const chromePath = resolveChrome();
  const stopPreview = explicitUrl ? () => {} : await startPreview();

  // Console output from the *worker* never reaches the page's CDP session, so
  // Chrome's own stderr log is the only place a worker exception surfaces.
  const logLines = [];
  const isRoot = (process.getuid?.() ?? null) === 0;
  const chrome = spawn(
    chromePath,
    [
      '--headless=new',
      '--disable-gpu',
      // Software WebGL, so the 3D rain renderer is exercised rather than skipped
      // by the capability probe. Chrome refuses to fall back without this.
      '--enable-unsafe-swiftshader',
      '--no-first-run',
      '--no-default-browser-check',
      '--enable-logging=stderr',
      '--v=1',
      // Sandboxing needs a non-root user namespace; a root container has none.
      ...(isRoot ? ['--no-sandbox'] : []),
      // Port 0: the browser picks a free port and reports it, so a socket
      // another instance half-holds cannot make this check fail.
      '--remote-debugging-port=0',
      `--user-data-dir=${profile}`,
      'about:blank',
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] },
  );
  chrome.stderr.on('data', (chunk) => {
    for (const line of String(chunk).split('\n')) {
      if (!line.trim()) continue;
      launchLog.push(line.trim());
      if (/CONSOLE|Uncaught|TypeError/.test(line)) logLines.push(line.trim());
    }
  });

  try {
    const target = await pageTarget(await devtoolsUrl());
    const client = connect(target.webSocketDebuggerUrl);
    await client.open;
    await client.send('Runtime.enable');
    await client.send('Page.enable');
    // Headless Chrome exposes no WebGPU adapter, but the normal run should prove
    // the WebGL2 rung deliberately instead of depending on the runner's GPU:
    // WebGPU is forced unavailable so the banner and the WebGL2 path are tested
    // everywhere, then the WebGL2 rung is refused to test 2D and static.
    await client.send('Page.addScriptToEvaluateOnNewDocument', {
      source: `(() => { try { Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined, configurable: true }); } catch {} })();`,
    });
    await client.send('Page.navigate', { url });

    const expression =
      "document.querySelector('[data-testid=\\\"build-status\\\"]')?.textContent ?? ''";
    /**
     * The status line and the density canvas, in one observation.
     *
     * The chain commits one consistent universe — density, scan, bars, ellipse,
     * toys — and can only do that after its last stage, but the field itself is
     * finished at `RECON`, the fourth of ten. The page therefore paints it then
     * and withholds everything measured from the previous field. That is an
     * ordering claim rather than a timing one, so it is checked as one: pixels on
     * the canvas *while* the status still reads "Assembling", at whatever speed
     * the machine runs. `lit` counts non-zero red pixels, which the heatmap's own
     * first stop guarantees for any density above zero and which zero stays
     * black at. A canvas that was never drawn has no `width` attribute at all.
     */
    const snapshot = `(() => {
      const status = document.querySelector('[data-testid="build-status"]')?.textContent ?? '';
      const canvas = document.querySelector('canvas[data-testid="density"]');
      let width = null;
      let lit = 0;
      if (canvas) {
        width = canvas.getAttribute('width');
        const context = canvas.getContext('2d');
        if (width !== null && context) {
          const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data;
          for (let i = 0; i < pixels.length; i += 4) if (pixels[i] > 0) lit += 1;
        }
      }
      return { status, width, lit };
    })()`;
    let text = '';
    let preview = null;
    for (let attempt = 0; attempt < 600; attempt += 1) {
      const reply = await client.send('Runtime.evaluate', {
        expression: snapshot,
        returnByValue: true,
      });
      const seen = reply.result?.result?.value ?? {};
      text = seen.status ?? '';
      // 32 is the default scene's grid; the canvas is checked against it below.
      if (!preview && seen.width === '32' && seen.lit > 0) {
        preview = seen;
      }
      if (text && !text.includes('Assembling')) break;
      await sleep(100);
    }

    if (!text || text.includes('Assembling')) {
      throw new Error(
        `the build never finished (last status: ${JSON.stringify(text)})\n` +
          diagnostics(client, logLines),
      );
    }
    // The whole boundary, not just the first stage: `Float32Array` and
    // `Uint32Array` in the status line are λ, the counts and the density as the
    // main thread received them, after the worker transferred their buffers.
    const match = STATUS.exec(text);
    if (!match) {
      throw new Error(`the build reported a failure: ${text}\n` + diagnostics(client, logLines));
    }
    // The field has to be on the canvas before the chain commits. Waiting for
    // the last stage to draw it is what the page used to do, and it is a third
    // of the visit.
    if (!preview) {
      throw new Error(
        'the density canvas was never painted while the chain was still running: ' +
          'the page waited for every stage to finish',
      );
    }
    if (!preview.status.includes('Assembling')) {
      throw new Error(
        `the density canvas was first painted only once the chain had committed ` +
          `(status: ${JSON.stringify(preview.status.slice(0, 160))})`,
      );
    }
    const observed = {
      rays: Number(match[1]),
      voxels: Number(match[2]),
      nnz: Number(match[3]),
      lambda: Number(match[4]),
      counts: Number(match[5]),
      events: Number(match[6]),
      density: Number(match[7]),
      steps: Number(match[8]),
      peakZ: Number(match[10]),
      voxel: Number(match[11]),
      peakAlpha: Number(match[12]),
    };
    const misplaced = Object.entries(EXPECTED)
      .filter(([field]) => field in observed)
      .filter(([field, want]) => observed[field] !== want)
      .map(([field, want]) => `${field}: expected ${want}, got ${observed[field]}`);
    if (!Number.isFinite(Number(match[9]))) {
      misplaced.push(`objective: not a finite number (${match[9]})`);
    }
    if (misplaced.length > 0) {
      throw new Error(
        `the build returned different numbers than this check pins:\n  ${misplaced.join('\n  ')}\n` +
          `  status: ${text}`,
      );
    }
    // Which wasm build the worker loaded is a claim about this browser, not a
    // build flag: Chrome supports simd128, so the probe must select the SIMD
    // module and the page must state it.
    const moduleRead = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const node = document.querySelector('[data-testid="module"]');
        return node
          ? { found: true, module: node.dataset.module ?? '', text: node.textContent ?? '' }
          : { found: false };
      })()`,
      returnByValue: true,
    });
    const loadedModule = moduleRead.result?.result?.value;
    if (!loadedModule?.found) {
      throw new Error('the page does not report which wasm module loaded\n' + diagnostics(client, logLines));
    }
    if (loadedModule.module !== 'simd') {
      throw new Error(
        `the worker loaded the ${String(loadedModule.module)} wasm module on a SIMD-capable browser`,
      );
    }
    if (!loadedModule.text.includes('simd128')) {
      throw new Error(`the module readout does not say which build it is: ${loadedModule.text}`);
    }

    // The store is only real if the browser's own IndexedDB holds the result:
    // the unit tests run against a fake, this runs against the engine.
    const stored = await client.send('Runtime.evaluate', {
      expression: `new Promise((resolve, reject) => {
        const open = indexedDB.open('umbra-compute');
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const request = open.result
            .transaction('results', 'readonly')
            .objectStore('results')
            .count();
          request.onsuccess = () => resolve(request.result);
          request.onerror = () => reject(request.error);
        };
      })`,
      awaitPromise: true,
      returnByValue: true,
    });
    const records = stored.result?.result?.value;
    if (records !== EXPECTED.records) {
      throw new Error(
        `the browser's IndexedDB holds ${String(records)} results, not ` +
          `${EXPECTED.records} (one per completed stage)\n` +
          diagnostics(client, logLines),
      );
    }

    // The canvas is the deliverable, not the status line. A field can be
    // transferred correctly and still never reach a pixel, so read back what the
    // page painted rather than trusting that a `density` prop was passed.
    const painted = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const canvas = document.querySelector('canvas[data-testid="density"]');
        if (!canvas) return { found: false };
        const context = canvas.getContext('2d');
        if (!context) return { found: true, width: canvas.width, height: canvas.height, lit: -1 };
        const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data;
        let lit = 0;
        let grey = 0;
        for (let i = 0; i < pixels.length; i += 4) {
          if (pixels[i] > 0) lit += 1;
          // The ellipse's antialiased stroke lands on the grey axis; the density
          // ramp is coloured, so equal channels above black can only be it.
          const r = pixels[i], g = pixels[i + 1], b = pixels[i + 2];
          if (r === g && g === b && r > 60) grey += 1;
        }
        return { found: true, width: canvas.width, height: canvas.height, lit, grey };
      })()`,
      returnByValue: true,
    });
    const drawn = painted.result?.result?.value;
    if (!drawn?.found) {
      throw new Error('the page has no density canvas\n' + diagnostics(client, logLines));
    }
    if (drawn.width !== 32 || drawn.height !== 32) {
      throw new Error(
        `the density canvas is ${drawn.width} x ${drawn.height}, not the 32 x 32 grid`,
      );
    }
    if (drawn.lit !== EXPECTED.litVoxels) {
      throw new Error(
        `the density canvas painted ${String(drawn.lit)} of ${EXPECTED.litVoxels} voxels`,
      );
    }
    // Neutral grey is not in the density ramp; only A7's fitted ellipse is. A
    // missing overlay leaves the field intact, so brightness alone cannot catch
    // it.
    // The scene's void is ~1 m across on a 0.5 m grid, so the fitted contour is
    // a small antialiased ring: a handful of pixels, not a large one. Zero is
    // the failure this catches.
    if (!(drawn.grey >= 4)) {
      throw new Error(
        `the density canvas has ${String(drawn.grey)} grey pixels; the fitted ellipse was not stroked`,
      );
    }

    // A7's posterior is a paragraph, but the convergence flag is the claim: a
    // chain that failed its gate must say so rather than print an interval.
    const posterior = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const card = document.querySelector('[data-testid="mcmc"]');
        if (!card) return { found: false };
        return {
          found: true,
          converged: card.dataset.converged,
          rHat: Number(card.dataset.rHat),
          ms: Number(card.dataset.ms),
          text: card.textContent || '',
        };
      })()`,
      returnByValue: true,
    });
    const mcmc = posterior.result?.result?.value;
    if (!mcmc?.found) {
      throw new Error('the page has no MCMC card\n' + diagnostics(client, logLines));
    }
    if (mcmc.converged !== 'true') {
      throw new Error(`the MCMC card reports converged=${String(mcmc.converged)}`);
    }
    if (!(mcmc.rHat > 0 && mcmc.rHat <= 1.1)) {
      throw new Error(`the MCMC card reports split-R̂ ${String(mcmc.rHat)}`);
    }
    if (!mcmc.text.includes('Split-R̂')) {
      throw new Error(`the MCMC card does not state its diagnostics: ${mcmc.text.slice(0, 120)}`);
    }
    if (!mcmc.text.includes('Bayes factor')) {
      throw new Error(`the MCMC card does not quote its Bayes factor: ${mcmc.text.slice(0, 160)}`);
    }
    // The evidence runs inside this task, so its cost is the task's: a page
    // load that suddenly spends seconds here should fail rather than be slow.
    if (!(mcmc.ms > 0 && mcmc.ms < 5000)) {
      throw new Error(`the MCMC task took ${String(mcmc.ms)} ms`);
    }

    // The σ map is a third canvas. Black is not a colour from its ramp: the
    // view paints an unconstrained voxel black, so a field with none black (or
    // all black) means the map either lost its NaNs or never arrived.
    const uncertain = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const sigma = document.querySelector('canvas[data-testid="sigma"]');
        if (!sigma) return { found: false };
        const pixels = sigma.getContext('2d').getImageData(0, 0, sigma.width, sigma.height).data;
        let black = 0;
        for (let i = 0; i < pixels.length; i += 4) {
          if (pixels[i] + pixels[i + 1] + pixels[i + 2] === 0) black += 1;
        }
        return { found: true, width: sigma.width, height: sigma.height, black };
      })()`,
      returnByValue: true,
    });
    const sigmaDrawn = uncertain.result?.result?.value;
    if (!sigmaDrawn?.found) {
      throw new Error('the page has no sigma canvas\n' + diagnostics(client, logLines));
    }
    if (sigmaDrawn.width !== 32 || sigmaDrawn.height !== 32) {
      throw new Error(
        `the sigma canvas is ${sigmaDrawn.width} x ${sigmaDrawn.height}, not the 32 x 32 grid`,
      );
    }
    if (sigmaDrawn.black === 0 || sigmaDrawn.black === 1024) {
      throw new Error(
        `the sigma canvas paints ${sigmaDrawn.black} of 1024 voxels black; ` +
          'some voxels must be unconstrained (black, not a ramp colour) and some measured',
      );
    }

    // The empirical σ map is a second question about the same fit. The button
    // must produce it, and the page must report a disagreement with the Laplace
    // map rather than printing the same numbers twice: the two maps are computed
    // by different machinery, so a landing page that shows one twice is a
    // result that never crossed the boundary.
    // A real mouse event rather than `element.click()`: React listens on the
    // root container, and a dispatched DOM click is not the same input path a
    // reader takes. The rectangle is read first so the press lands on the
    // button whatever the page's scroll position is.
    const buttonAt = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const button = document.querySelector('[data-testid="bootstrap-measure"]');
        if (!button) return null;
        button.scrollIntoView({ block: 'center' });
        const rect = button.getBoundingClientRect();
        return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
      })()`,
      returnByValue: true,
    });
    const box = buttonAt.result?.result?.value;
    if (!box) {
      throw new Error(
        'the page has no bootstrap button\n' + diagnostics(client, logLines),
      );
    }
    for (const type of ['mousePressed', 'mouseReleased']) {
      await client.send('Input.dispatchMouseEvent', {
        type,
        x: box.x,
        y: box.y,
        button: 'left',
        clickCount: 1,
      });
    }

    const bootstrapped = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const node = document.querySelector('[data-testid="bootstrap"]');
          if (node && node.dataset.replicates === '16') {
            return {
              found: true,
              replicates: Number(node.dataset.replicates),
              ratio: Number(node.dataset.worstRatio),
              text: node.textContent ?? '',
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        const node = document.querySelector('[data-testid="bootstrap"]');
        return {
          found: false,
          reason: 'never measured',
          replicates: node?.dataset.replicates ?? null,
          button: Boolean(document.querySelector('[data-testid="bootstrap-measure"]')),
          status: document.querySelector('[data-testid="build-status"]')?.textContent ?? '',
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const bootstrapDrawn = bootstrapped.result?.result?.value;
    if (!bootstrapDrawn?.found) {
      throw new Error(
        `the bootstrap never arrived (${bootstrapDrawn?.reason ?? 'no result'}; ` +
          `replicates=${String(bootstrapDrawn?.replicates)}, ` +
          `button still present=${String(bootstrapDrawn?.button)}, status: ${String(
            bootstrapDrawn?.status,
          ).slice(0, 300)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (bootstrapDrawn.replicates !== 16) {
      throw new Error(`the page reports ${bootstrapDrawn.replicates} replicates, not 16`);
    }
    if (!(bootstrapDrawn.ratio > 1 && Number.isFinite(bootstrapDrawn.ratio))) {
      throw new Error(
        `the bootstrap disagrees with Laplace by ${String(bootstrapDrawn.ratio)}×: ` +
          'a ratio at or below one means the same map was reported twice',
      );
    }
    if (!bootstrapDrawn.text.includes('empirical')) {
      throw new Error(`the bootstrap card does not say what it measured: ${bootstrapDrawn.text.slice(0, 160)}`);
    }

    // The caption is the only place the exact posterior's measurements sit
    // beside the bars, and a stale constant there would be a claim the tree no
    // longer supports. The numbers are read off the element's attributes, so
    // the check compares data with the recorded row rather than with prose.
    const sampledAt = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const node = document.querySelector('[data-testid="sampled-posterior"]');
        if (!node) return null;
        return {
          coverage: Number(node.dataset.coverage),
          p50: Number(node.dataset.p50),
          text: node.textContent ?? '',
        };
      })()`,
      returnByValue: true,
    });
    const sampled = sampledAt.result?.result?.value;
    if (!sampled) {
      throw new Error(
        'the card does not state the sampled posterior\n' + diagnostics(client, logLines),
      );
    }
    if (Math.abs(sampled.coverage - 0.69) > 1e-9 || Math.abs(sampled.p50 - 0.669) > 1e-9) {
      throw new Error(
        `the card reports coverage ${String(sampled.coverage)} and p50 ${String(sampled.p50)}, ` +
          'not the recorded 0.69 / 0.669',
      );
    }
    for (const stated of ['0.191', '1.370', '69.0']) {
      if (!sampled.text.includes(stated)) {
        throw new Error(
          `the sampled-posterior caption does not state ${stated}: ${sampled.text.slice(0, 200)}`,
        );
      }
    }

    // The sampled bars are opt-in because the chain costs seconds, and this is
    // the only check that the whole path works: task, worker, transferred
    // arrays and the canvas they land on. The wait is bounded by the chain's
    // own measured cost — 11.5 s in the wasm build for this scene — rather than
    // by a guess, so a regression shows up as a timeout here.
    const sampledBars = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const button = document.querySelector('[data-testid="posterior-sample"]');
        if (!button) return { found: false };
        button.click();
        for (let attempt = 0; attempt < 900; attempt += 1) {
          const map = document.querySelector('[data-testid="sampled-map"]');
          if (map) {
            return {
              found: true,
              seconds: Number(map.dataset.seconds),
              samples: Number(map.dataset.samples),
              frozen: Number(map.dataset.frozen),
              text: map.textContent ?? '',
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 200));
        }
        return { found: true, timeout: true };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const bars = sampledBars.result?.result?.value;
    if (!bars?.found) {
      throw new Error('the card has no way to ask for the sampled bars\n' + diagnostics(client, logLines));
    }
    if (bars.timeout) {
      throw new Error(`the sampled bars never arrived within 180 s\n` + diagnostics(client, logLines));
    }
    if (bars.samples !== 2000) {
      throw new Error(`the sampled map kept ${String(bars.samples)} draws, not the 2000 the budget thins to`);
    }
    if (!(bars.seconds > 1 && Number.isFinite(bars.seconds))) {
      throw new Error(`the card measured ${String(bars.seconds)} s for the chain: a free chain would mean it never ran`);
    }
    if (!(bars.text.includes('draws per voxel') && bars.text.includes(' s on this machine'))) {
      throw new Error(`the sampled caption does not say what it paid: ${bars.text.slice(0, 200)}`);
    }

    // The scan's field is a second canvas, and it is only a picture if `Z`
    // reached a pixel. Comparing it with the density canvas proves the two hold
    // different data: a fallback that painted rho twice would pass a brightness
    // count and fail this.
    const scanned = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const density = document.querySelector('canvas[data-testid="density"]');
        const scan = document.querySelector('canvas[data-testid="scan"]');
        if (!scan) return { found: false };
        const d = density.getContext('2d').getImageData(0, 0, density.width, density.height).data;
        const s = scan.getContext('2d').getImageData(0, 0, scan.width, scan.height).data;
        let identical = d.length === s.length;
        for (let i = 0; identical && i < s.length; i += 1) {
          if (d[i] !== s[i]) identical = false;
        }
        return { found: true, width: scan.width, height: scan.height, identical };
      })()`,
      returnByValue: true,
    });
    const scanDrawn = scanned.result?.result?.value;
    if (!scanDrawn?.found) {
      throw new Error('the page has no scan canvas\n' + diagnostics(client, logLines));
    }
    if (scanDrawn.width !== 32 || scanDrawn.height !== 32) {
      throw new Error(
        `the scan canvas is ${scanDrawn.width} x ${scanDrawn.height}, not the 32 x 32 grid`,
      );
    }
    if (scanDrawn.identical) {
      throw new Error(
        'the scan canvas is a copy of the density canvas: the Z field never arrived',
      );
    }

    // A12's rain is the only stage whose result is individuals rather than a
    // field, and it has two renderers: geometry in WebGL when the browser has a
    // context, pixels in 2D when it does not. A panel that exists and never drew
    // passes every other check, so each branch proves the sample reached it.
    // The reveal is an animation, so the check waits for it to finish rather
    // than asserting on a half-drawn frame.
    const rain = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const banner = () => {
          const node = document.querySelector('[data-testid="rain-fallback"]');
          return node ? { kind: node.dataset.rendererKind, text: node.textContent ?? '' } : null;
        };
        const host = document.querySelector('[data-testid="rain3d"]');
        if (host) {
          for (let attempt = 0; attempt < 150; attempt += 1) {
            if (host.dataset.complete === 'true') break;
            await new Promise((resolve) => setTimeout(resolve, 100));
          }
          const bannerInfo = banner();
          const canvas = host.querySelector('canvas');
          const context = canvas?.getContext('webgl2');
          return {
            kind: 'webgl',
            found: true,
            drawn: Number(host.dataset.drawn),
            survivors: Number(host.dataset.survivors),
            complete: host.dataset.complete === 'true',
            frameMs: host.dataset.frameMs === '' ? null : Number(host.dataset.frameMs),
            frames: Number(host.dataset.frames),
            intervalMs:
              host.dataset.intervalMs === '' ? null : Number(host.dataset.intervalMs),
            renderer: host.dataset.renderer,
            rendererKind: host.dataset.rendererKind ?? '',
            banner: bannerInfo,
            width: canvas?.width ?? 0,
            loss: context ? context.isContextLost() : true,
          };
        }
        const canvas = document.querySelector('canvas[data-testid="rain"]');
        if (!canvas) return { found: false };
        for (let attempt = 0; attempt < 100; attempt += 1) {
          if (canvas.dataset.complete === 'true') break;
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        const complete = canvas.dataset.complete === 'true';
        const frameMs = canvas.dataset.frameMs === '' ? null : Number(canvas.dataset.frameMs);
        const frames = Number(canvas.dataset.frames);
        const bannerInfo = banner();
        const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
        let lit = 0;
        for (let i = 0; i < pixels.length; i += 4) if (pixels[i + 3] > 0) lit += 1;
        return {
          kind: 'canvas2d',
          found: true,
          width: canvas.width,
          height: canvas.height,
          drawn: Number(canvas.dataset.drawn),
          survivors: Number(canvas.dataset.survivors),
          lit,
          complete,
          frameMs,
          frames,
          rendererKind: bannerInfo?.kind ?? '',
          banner: bannerInfo,
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const drew = rain.result?.result?.value;
    if (!drew?.found) {
      throw new Error('the page has no rain view\n' + diagnostics(client, logLines));
    }
    if (!(drew.survivors > 0)) {
      throw new Error(`the muon sample produced ${String(drew.survivors)} survivors`);
    }
    if (!drew.complete) {
      throw new Error('the rain never finished its reveal');
    }
    if (!(drew.frameMs > 0)) {
      throw new Error(`the rain reports no frame cost: ${String(drew.frameMs)}`);
    }
    if (drew.kind === 'webgl') {
      if (!(drew.width >= 320)) {
        throw new Error(`the WebGL rain canvas is ${drew.width} px wide`);
      }
      if (drew.loss) {
        throw new Error('the WebGL context was lost before the reveal finished');
      }
      if (drew.rendererKind !== 'webgl2') {
        throw new Error(
          `the 3D stage reports renderer ${String(drew.rendererKind)}, not the WebGL2 fallback`,
        );
      }
      if (
        !drew.banner ||
        drew.banner.kind !== 'webgl2' ||
        !drew.banner.text.includes('WebGL2 fallback')
      ) {
        throw new Error(
          `the WebGL2 fallback banner is missing or wrong: ${JSON.stringify(drew.banner)}`,
        );
      }
      if (!(drew.drawn > 100)) {
        throw new Error(`the 3D view drew ${String(drew.drawn)} of ${drew.survivors} tracks`);
      }
      // One draw call is the point: the paint must fit in a 60 fps frame even
      // on a software rasteriser, which is what the harness runs.
      if (!(drew.frames >= 2 && drew.frameMs < 16.7)) {
        throw new Error(
          `the 3D view painted a frame in ${String(drew.frameMs)} ms over ${String(
            drew.frames,
          )} frames (budget 16.7)`,
        );
      }
      if (drew.intervalMs !== null && !(drew.intervalMs > 0)) {
        throw new Error(`the 3D view reports a ${String(drew.intervalMs)} ms cadence`);
      }
    } else {
      if (drew.width !== 32 || drew.height !== 32) {
        throw new Error(
          `the rain canvas is ${drew.width} x ${drew.height}, not the 32 x 32 grid`,
        );
      }
      if (!(drew.lit > 0)) {
        throw new Error('the rain canvas never painted a track');
      }
      if (
        !drew.banner ||
        drew.banner.kind !== 'canvas2d' ||
        !drew.banner.text.includes('2D pixels')
      ) {
        throw new Error(
          `the 2D fallback banner is missing or wrong: ${JSON.stringify(drew.banner)}`,
        );
      }
      if (!(drew.frameMs < 16.7)) {
        throw new Error(
          `the rain painted a frame in ${String(drew.frameMs)} ms (budget 16.7)`,
        );
      }
    }

    // The look-elsewhere stage is what turns a local Z into a statement about
    // the whole search. It must be about the same peak the scan reported: a
    // calibration paired with another dataset would still print a plausible
    // number, so the peak is compared rather than merely present.
    const lee = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const node = document.querySelector('[data-testid="lee"]');
        if (!node) return { found: false };
        return {
          found: true,
          toys: Number(node.dataset.toys),
          peakZ: Number(node.dataset.peakZ),
          globalP: Number(node.dataset.globalP),
        };
      })()`,
      returnByValue: true,
    });
    const calibrated = lee.result?.result?.value;
    if (!calibrated?.found) {
      throw new Error(
        'the page has no look-elsewhere readout\n' + diagnostics(client, logLines),
      );
    }
    if (calibrated.toys !== EXPECTED.leeToys) {
      throw new Error(
        `the calibration ran ${String(calibrated.toys)} toys, not ${EXPECTED.leeToys}`,
      );
    }
    // The status line carries the peak to two decimals, so compare at that
    // precision rather than demanding the full f32.
    if (Math.abs(calibrated.peakZ - observed.peakZ) > 0.005) {
      throw new Error(
        `the calibration is about a ${calibrated.peakZ.toFixed(2)}σ peak, but the scan reported ${observed.peakZ}σ`,
      );
    }
    if (!(calibrated.globalP > 0 && calibrated.globalP <= 1)) {
      throw new Error(
        `the calibration reported a global p of ${String(calibrated.globalP)}`,
      );
    }

    // The correction is drawn as well as quoted: the curve has to reach an SVG
    // path, one point per threshold, or the figure is an empty frame that still
    // looks finished.
    const curve = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const svg = document.querySelector('[data-testid="global-p"]');
        if (!svg) return { found: false };
        const path = svg.querySelector('path.global-p-curve');
        const d = path?.getAttribute('d') ?? '';
        const model = svg.querySelector('path.global-p-model')?.getAttribute('d') ?? '';
        const band = svg.querySelector('path.global-p-band')?.getAttribute('d') ?? '';
        const toys = svg.querySelector('[data-testid="global-p-toys"]');
        return {
          found: true,
          points: (d.match(/[ML]/g) ?? []).length,
          label: svg.getAttribute('aria-label') ?? '',
          model: svg.getAttribute('data-model'),
          modelPoints: (model.match(/[ML]/g) ?? []).length,
          bandPoints: (band.match(/[ML]/g) ?? []).length,
          toysMark: toys ? Number(toys.dataset.maxZ) : 0,
        };
      })()`,
      returnByValue: true,
    });
    const curveDrawn = curve.result?.result?.value;
    if (!curveDrawn?.found) {
      throw new Error('the page has no global-p curve\n' + diagnostics(client, logLines));
    }
    if (curveDrawn.points !== 121) {
      throw new Error(
        `the curve has ${String(curveDrawn.points)} points, not the 121 samples 0-6σ needs`,
      );
    }
    if (!curveDrawn.label.includes('background-only toys')) {
      throw new Error(`the curve's label does not say what it is from: ${curveDrawn.label}`);
    }
    // The model branch is drawn only when the toys measured an excursion at the
    // anchor. Either way the SVG must agree with itself: a `model` label with no
    // path is an empty promise, and a path under a `none` label is a model drawn
    // from nothing.
    if (curveDrawn.model === 'model') {
      if (!(curveDrawn.modelPoints >= 40)) {
        throw new Error(
          `the page says it draws the Gross–Vitells model but its path has ${String(curveDrawn.modelPoints)} points`,
        );
      }
      // As many points as the centre line: a band with half the samples would be
      // a different curve, not the width of this one.
      if (curveDrawn.bandPoints !== 2 * curveDrawn.modelPoints) {
        throw new Error(
          `the model's band has ${String(curveDrawn.bandPoints)} points for a ${String(curveDrawn.modelPoints)}-point curve`,
        );
      }
      // The measured part of the curve ends at the largest maximum in the null,
      // and with an excursion at the anchor that maximum is above u0 = 2.5σ.
      if (!(curveDrawn.toysMark > 2.5 && curveDrawn.toysMark < 6)) {
        throw new Error(
          `the page does not mark where the toys stop (max Z ${String(curveDrawn.toysMark)})`,
        );
      }
      if (!curveDrawn.label.includes('largest maximum among the toys')) {
        throw new Error(`the curve's label does not say where the toys stop: ${curveDrawn.label}`);
      }
    } else if (
      curveDrawn.model !== 'none' ||
      curveDrawn.modelPoints !== 0 ||
      curveDrawn.bandPoints !== 0 ||
      curveDrawn.toysMark !== 0
    ) {
      throw new Error(
        `the model branch is ${String(curveDrawn.model)} with ${String(curveDrawn.modelPoints)} points`,
      );
    }

    // A rate without its interval reads as precise. The peak's p must arrive
    // with its Wilson width and the floor of what this toy count can express.
    const reading = await client.send('Runtime.evaluate', {
      expression: `document.querySelector('[data-testid="lee"]')?.textContent ?? ''`,
      returnByValue: true,
    });
    const paragraph = reading.result?.result?.value ?? '';
    if (!/± 0\.\d{3} at 95%/.test(paragraph)) {
      throw new Error(
        `the global p does not quote its 95% interval: ${paragraph.slice(0, 160)}`,
      );
    }
    if (!/cannot express anything below 0\.\d{4}/.test(paragraph)) {
      throw new Error(
        `the readout does not say what the toy count can resolve: ${paragraph.slice(0, 160)}`,
      );
    }

    // A8's trace is a fourth kind of result: one ratio per exposure window, and
    // a band. It has to arrive as a drawn path, not a paragraph, and its last
    // point has to be on the boundary the card names — a trace that stopped
    // inside the band would report a decision it never reached.
    const srt = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const svg = document.querySelector('[data-testid="timeline"]');
        if (!svg) return { found: false };
        const d = svg.querySelector('path.srt-trace')?.getAttribute('d') ?? '';
        return {
          found: true,
          points: (d.match(/[ML]/g) ?? []).length,
          windows: Number(svg.dataset.windows),
          stoppedAt: svg.dataset.stoppedAt,
          crossing: svg.dataset.crossing,
          upper: Number(svg.dataset.upper),
          lower: Number(svg.dataset.lower),
          final: Number(svg.dataset.final),
          label: svg.getAttribute('aria-label') ?? '',
        };
      })()`,
      returnByValue: true,
    });
    const trace = srt.result?.result?.value;
    if (!trace?.found) {
      throw new Error('the page has no sequential trace\n' + diagnostics(client, logLines));
    }
    if (trace.points !== trace.windows) {
      throw new Error(
        `the trace has ${String(trace.points)} points for ${String(trace.windows)} windows`,
      );
    }
    if (!(trace.windows >= 2 && trace.windows <= 24)) {
      throw new Error(`the trace consumed ${String(trace.windows)} of 24 windows`);
    }
    if (!(trace.upper > trace.lower)) {
      throw new Error(
        `the band is empty: A = ${String(trace.upper)}, B = ${String(trace.lower)}`,
      );
    }
    // The decision and the path must agree with each other.
    if (trace.crossing === 'upper') {
      if (!(trace.final >= trace.upper)) {
        throw new Error(`the trace claims A = ${trace.upper} but ends at ${trace.final}`);
      }
      if (Number(trace.stoppedAt) !== trace.windows - 1) {
        throw new Error(`the trace ends at ${trace.stoppedAt}, not at its last window`);
      }
    } else if (trace.crossing === 'lower') {
      if (!(trace.final <= trace.lower)) {
        throw new Error(`the trace claims B = ${trace.lower} but ends at ${trace.final}`);
      }
      if (Number(trace.stoppedAt) !== trace.windows - 1) {
        throw new Error(`the trace ends at ${trace.stoppedAt}, not at its last window`);
      }
    } else if (trace.crossing === 'none') {
      if (trace.stoppedAt !== '') {
        throw new Error(`an undecided trace reports a crossing at ${trace.stoppedAt}`);
      }
      if (!(trace.final > trace.lower && trace.final < trace.upper)) {
        throw new Error(`an undecided trace ends outside the band at ${trace.final}`);
      }
    } else {
      throw new Error(`the trace crosses ${JSON.stringify(trace.crossing)}`);
    }
    if (!trace.label.includes('sequential log-likelihood ratio')) {
      throw new Error(`the trace's label does not say what it is: ${trace.label}`);
    }

    // The window is a control, not a caption. Moving both sliders to the full
    // positive range must change the pixels: a slider wired only to the legend
    // would leave this canvas identical and read as working.
    const moved = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const canvas = document.querySelector('canvas[data-testid="density"]');
        const context = canvas.getContext('2d');
        const before = context.getImageData(0, 0, canvas.width, canvas.height).data;
        const sliders = [...document.querySelectorAll('.window input[type="range"]')];
        if (sliders.length !== 2) return { found: false, sliders: sliders.length };
        const set = (input, value) => {
          const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
          setter.call(input, String(value));
          input.dispatchEvent(new Event('input', { bubbles: true }));
        };
        set(sliders[0], 0);
        set(sliders[1], 100);
        await new Promise((resolve) => setTimeout(resolve, 250));
        const after = context.getImageData(0, 0, canvas.width, canvas.height).data;
        let changed = 0;
        for (let i = 0; i < after.length; i += 1) { if (before[i] !== after[i]) changed += 1; }
        return { found: true, changed };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const windowed = moved.result?.result?.value;
    if (!windowed?.found) {
      throw new Error(
        `the page has ${String(windowed?.sliders)} window sliders, not two\n` +
          diagnostics(client, logLines),
      );
    }
    if (!(windowed.changed > 0)) {
      throw new Error('moving the window to 0–100% painted the same pixels');
    }

    // The toy count is a control with a measured cost, not a constant. Changing
    // it must re-run the calibration and report the new count and its time; a
    // select wired to nothing would leave the old answer on the page.
    const retooled = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const select = document.querySelector('[data-testid="toys"]');
        if (!select) return { found: false };
        const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set;
        setter.call(select, '50');
        select.dispatchEvent(new Event('change', { bubbles: true }));
        for (let attempt = 0; attempt < 100; attempt += 1) {
          await new Promise((resolve) => setTimeout(resolve, 100));
          const node = document.querySelector('[data-testid="lee"]');
          if (node?.dataset.toys === '50') {
            return {
              found: true,
              toys: 50,
              ms: document.querySelector('[data-testid="toys-ms"]')?.textContent ?? '',
            };
          }
        }
        return { found: true, toys: -1, ms: '' };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const retuned = retooled.result?.result?.value;
    if (!retuned?.found) {
      throw new Error('the page has no toy-count control\n' + diagnostics(client, logLines));
    }
    if (retuned.toys !== 50) {
      throw new Error(
        `changing the toy count left ${String(retuned.toys)} toys on the page`,
      );
    }
    if (!/^\d+ ms$/.test(retuned.ms)) {
      throw new Error(
        `the toy count reports no measured time: ${JSON.stringify(retuned.ms)}`,
      );
    }

    // Changing the toy count re-runs the whole pipeline, and the reader has
    // already asked for the sampled bars, so that re-run reaches `POSTERIOR`
    // again on the same counts. The map must come back marked as reused rather
    // than as a second chain: a page that resubmitted the task would report a
    // fresh wait here, and one that dropped the map would report nothing.
    const reused = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const map = document.querySelector('[data-testid="sampled-map"]');
        if (!map) return { found: false };
        return {
          found: true,
          reused: map.dataset.reused,
          seconds: Number(map.dataset.seconds),
          text: map.textContent ?? '',
        };
      })()`,
      returnByValue: true,
    });
    const kept = reused.result?.result?.value;
    if (!kept?.found) {
      throw new Error(
        'the sampled map disappeared when the pipeline re-ran for a new toy count',
      );
    }
    if (kept.reused !== 'true') {
      throw new Error(
        `the sampled map was re-run (reused=${String(kept.reused)}) for the same counts, ` +
          'not kept from the chain already on screen',
      );
    }
    if (!(kept.seconds > 1) || !kept.text.includes('kept from earlier in this session')) {
      throw new Error(
        `the reused map does not say where it came from: ${kept.text.slice(0, 200)}`,
      );
    }

    // ---- Portfolio views: Detect, Design, Characterise (#190) ----
    // Detect is the scan and the look-elsewhere calibration read as one claim:
    // the local peak, the search-wide p and the extrapolated threshold must be
    // the same numbers the scan and the toy count above produced.
    await client.send('Runtime.evaluate', {
      expression: `document.querySelector('[data-testid="view-detect"]').click()`,
      returnByValue: true,
    });
    const detectRead = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 100; attempt += 1) {
          const claim = document.querySelector('[data-testid="detect-claim"]');
          const svg = document.querySelector('[data-testid="global-p"]');
          if (claim && svg) {
            const path = svg.querySelector('path.global-p-curve');
            return {
              found: true,
              peakZ: Number(claim.dataset.peakZ),
              globalP: Number(claim.dataset.globalP),
              toys: Number(claim.dataset.toys),
              z3: claim.dataset.z3sigma,
              text: claim.textContent ?? '',
              points: ((path?.getAttribute('d') ?? '').match(/[ML]/g) ?? []).length,
              label: svg.getAttribute('aria-label') ?? '',
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return { found: false };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const detect = detectRead.result?.result?.value;
    if (!detect?.found) {
      throw new Error('the Detect view has no claim\n' + diagnostics(client, logLines));
    }
    if (Math.abs(detect.peakZ - observed.peakZ) > 0.005) {
      throw new Error(
        `the Detect view claims a ${detect.peakZ.toFixed(2)}σ peak, but the scan reported ${observed.peakZ}σ`,
      );
    }
    if (!(detect.globalP > 0 && detect.globalP <= 1)) {
      throw new Error(`the Detect view reports a global p of ${String(detect.globalP)}`);
    }
    if (detect.toys !== 50) {
      throw new Error(`the Detect claim was built from ${detect.toys} toys, not the 50 on screen`);
    }
    if (!detect.text.includes('global') || !detect.text.includes('one claim')) {
      throw new Error(`the Detect claim does not read as one statement: ${detect.text.slice(0, 200)}`);
    }
    if (detect.points !== 121) {
      throw new Error(`the Detect curve has ${detect.points} points, not the 121 samples`);
    }
    if (!detect.label.includes('50 background-only toys')) {
      throw new Error(`the Detect curve is not tied to the 50 toys: ${detect.label}`);
    }

    // Design is A9's utility map: the controls must re-run the task on a new
    // candidate count, not merely relabel the chart. The SVG's bar count, its
    // greedy order length and its utility sum all move.
    await client.send('Runtime.evaluate', {
      expression: `document.querySelector('[data-testid="view-design"]').click()`,
      returnByValue: true,
    });
    const firstDesign = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const svg = document.querySelector('[data-testid="design-map"]');
          if (svg && svg.dataset.candidates === '16') {
            return {
              found: true,
              candidates: Number(svg.dataset.candidates),
              order: (svg.dataset.order ?? '').split(',').filter(Boolean),
              bars: svg.querySelectorAll('rect.design-bar').length,
              sum: Number(svg.dataset.utilitySum),
              best: Number(svg.dataset.best),
              caption: svg.closest('figure')?.textContent ?? '',
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return { found: false, error: document.querySelector('[data-testid="design-error"]')?.textContent ?? '' };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const designBefore = firstDesign.result?.result?.value;
    if (!designBefore?.found) {
      throw new Error(
        `the Design view never produced 16 candidates (${String(designBefore?.error)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (designBefore.bars !== 16 || designBefore.order.length !== 16) {
      throw new Error(
        `the Design map has ${designBefore.bars} bars and ${designBefore.order.length} greedy entries for 16 candidates`,
      );
    }
    if (!(designBefore.sum > 0) || !Number.isFinite(designBefore.sum)) {
      throw new Error(`the Design utility sum is ${String(designBefore.sum)}`);
    }
    if (!designBefore.caption.includes('greedy order')) {
      throw new Error(`the Design view does not state its order: ${designBefore.caption.slice(0, 160)}`);
    }
    const redesigned = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const select = document.querySelector('[data-testid="design-candidates"]');
        if (!select) return { found: false };
        const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set;
        setter.call(select, '12');
        select.dispatchEvent(new Event('change', { bubbles: true }));
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const svg = document.querySelector('[data-testid="design-map"]');
          if (svg && svg.dataset.candidates === '12') {
            return {
              found: true,
              candidates: Number(svg.dataset.candidates),
              order: (svg.dataset.order ?? '').split(',').filter(Boolean),
              bars: svg.querySelectorAll('rect.design-bar').length,
              sum: Number(svg.dataset.utilitySum),
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return { found: false, error: document.querySelector('[data-testid="design-error"]')?.textContent ?? '' };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const designAfter = redesigned.result?.result?.value;
    if (!designAfter?.found) {
      throw new Error(
        `changing the candidate count never produced 12 candidates (${String(designAfter?.error)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (designAfter.bars !== 12 || designAfter.order.length !== 12) {
      throw new Error(
        `the Design map re-ran with ${designAfter.bars} bars and ${designAfter.order.length} greedy entries, not 12`,
      );
    }
    if (designAfter.sum === designBefore.sum) {
      throw new Error('changing the candidate count left the utility sum identical');
    }

    // Characterise is A10's local PSF and its coverage rose, plus A7's posterior
    // card. The voxel slider must recompute the response: the canvas and its
    // peak index both have to move, and the rose must arrive as spokes.
    await client.send('Runtime.evaluate', {
      expression: `document.querySelector('[data-testid="view-characterise"]').click()`,
      returnByValue: true,
    });
    const firstP = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const canvas = document.querySelector('canvas[data-testid="psf"]');
          const rose = document.querySelector('[data-testid="coverage-rose"]');
          const card = document.querySelector('[data-testid="mcmc"]');
          if (canvas && canvas.dataset.voxel === '529' && rose && card) {
            const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
            let lit = 0;
            for (let i = 0; i < pixels.length; i += 4) {
              if (pixels[i] + pixels[i + 1] + pixels[i + 2] > 0) lit += 1;
            }
            return {
              found: true,
              width: canvas.width,
              height: canvas.height,
              voxel: Number(canvas.dataset.voxel),
              peak: Number(canvas.dataset.peakIndex),
              lit,
              roseBins: Number(rose.dataset.bins),
              spokes: rose.querySelectorAll('line.rose-spoke').length,
              mcmc: card.dataset.converged,
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return { found: false, error: document.querySelector('[data-testid="psf-error"]')?.textContent ?? '' };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const psfBefore = firstP.result?.result?.value;
    if (!psfBefore?.found) {
      throw new Error(
        `the Characterise view never produced the PSF for voxel 529 (${String(psfBefore?.error)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (psfBefore.width !== 32 || psfBefore.height !== 32) {
      throw new Error(`the PSF canvas is ${psfBefore.width} x ${psfBefore.height}, not 32 x 32`);
    }
    if (!(psfBefore.lit > 0)) {
      throw new Error('the PSF canvas painted no voxel');
    }
    if (psfBefore.peak !== 529) {
      throw new Error(`the PSF for voxel 529 peaks at voxel ${psfBefore.peak}, not its own voxel`);
    }
    if (!(psfBefore.roseBins > 0) || psfBefore.spokes !== psfBefore.roseBins) {
      throw new Error(
        `the coverage rose has ${psfBefore.spokes} spokes for ${psfBefore.roseBins} bins`,
      );
    }
    if (psfBefore.mcmc !== 'true') {
      throw new Error(`the Characterise view's MCMC card reports converged=${String(psfBefore.mcmc)}`);
    }
    const secondP = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const slider = document.querySelector('[data-testid="psf-voxel"]');
        if (!slider) return { found: false };
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        setter.call(slider, '527');
        slider.dispatchEvent(new Event('input', { bubbles: true }));
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const canvas = document.querySelector('canvas[data-testid="psf"]');
          const rose = document.querySelector('[data-testid="coverage-rose"]');
          if (canvas && canvas.dataset.voxel === '527' && rose?.dataset.voxel === '527') {
            const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
            let lit = 0;
            for (let i = 0; i < pixels.length; i += 4) {
              if (pixels[i] + pixels[i + 1] + pixels[i + 2] > 0) lit += 1;
            }
            return {
              found: true,
              voxel: Number(canvas.dataset.voxel),
              peak: Number(canvas.dataset.peakIndex),
              lit,
              roseBins: Number(rose.dataset.bins),
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return { found: false, error: document.querySelector('[data-testid="psf-error"]')?.textContent ?? '' };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const psfAfter = secondP.result?.result?.value;
    if (!psfAfter?.found) {
      throw new Error(
        `moving the voxel slider never produced the PSF for 527 (${String(psfAfter?.error)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (psfAfter.peak !== 527) {
      throw new Error(`the PSF for voxel 527 peaks at voxel ${psfAfter.peak}, not its own voxel`);
    }
    if (!(psfAfter.lit > 0) || (psfAfter.lit === psfBefore.lit && psfAfter.peak === psfBefore.peak)) {
      throw new Error('moving the voxel slider did not change the PSF canvas');
    }

    // Posterior is A7's chain and the sampled marginal as one view: the corner
    // plot must draw the varying parameters and the three volume maps must be
    // painted and distinct from each other.
    await client.send('Runtime.evaluate', {
      expression: `document.querySelector('[data-testid="view-posterior"]').click()`,
      returnByValue: true,
    });
    const posteriorRead = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const svg = document.querySelector('[data-testid="corner-plot"]');
          const lower = document.querySelector('canvas[data-testid="posterior-lower"]');
          const upper = document.querySelector('canvas[data-testid="posterior-upper"]');
          const sigma = document.querySelector('canvas[data-testid="posterior-sigma"]');
          if (svg && lower && upper && sigma) {
            const pixels = (canvas) => canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
            const lit = (data) => {
              let n = 0;
              for (let i = 0; i < data.length; i += 4) if (data[i] + data[i + 1] + data[i + 2] > 0) n += 1;
              return n;
            };
            const same = (a, b) => {
              if (a.length !== b.length) return false;
              for (let i = 0; i < a.length; i += 1) if (a[i] !== b[i]) return false;
              return true;
            };
            const pLower = pixels(lower);
            const pUpper = pixels(upper);
            const pSigma = pixels(sigma);
            const mapNode = document.querySelector('[data-testid="posterior-maps"]');
            return {
              found: true,
              variables: Number(svg.dataset.variables),
              cornerSamples: Number(svg.dataset.samples),
              circles: Number(svg.dataset.circles),
              bins: Number(svg.dataset.bins),
              label: svg.getAttribute('aria-label') ?? '',
              lower: lit(pLower),
              upper: lit(pUpper),
              sigma: lit(pSigma),
              width: lower.width,
              height: lower.height,
              distinct: !same(pLower, pUpper) && !same(pLower, pSigma) && !same(pUpper, pSigma),
              mapSamples: mapNode ? Number(mapNode.dataset.samples) : 0,
              spokes: svg.querySelectorAll('circle.corner-dot').length,
              bars: svg.querySelectorAll('rect.corner-bar').length,
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return {
          found: false,
          maps: Boolean(document.querySelector('[data-testid="posterior-maps"]')),
          corner: Boolean(document.querySelector('[data-testid="corner-plot"]')),
          pending: document.querySelector('[data-testid="corner-plot-pending"]')?.textContent ?? '',
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const posteriorDrawn = posteriorRead.result?.result?.value;
    if (!posteriorDrawn?.found) {
      throw new Error(
        `the Posterior view did not draw its corner plot and maps (maps=${String(posteriorDrawn?.maps)}, corner=${String(posteriorDrawn?.corner)}, pending=${String(posteriorDrawn?.pending)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (!(posteriorDrawn.variables >= 2)) {
      throw new Error(
        `the corner plot drew ${posteriorDrawn.variables} parameters; the ellipse posterior moves at least two`,
      );
    }
    if (!(posteriorDrawn.cornerSamples > 1000)) {
      throw new Error(`the corner plot has ${posteriorDrawn.cornerSamples} draws`);
    }
    if (!(posteriorDrawn.circles > 0) || posteriorDrawn.spokes !== posteriorDrawn.circles) {
      throw new Error(
        `the corner plot has ${posteriorDrawn.spokes} circles for ${posteriorDrawn.circles} plotted points`,
      );
    }
    if (!(posteriorDrawn.bins > 0) || posteriorDrawn.bars !== posteriorDrawn.bins) {
      throw new Error(
        `the corner plot has ${posteriorDrawn.bars} histogram bars for ${posteriorDrawn.bins} bins`,
      );
    }
    if (!posteriorDrawn.label.includes('Corner plot')) {
      throw new Error(
        `the corner plot's label does not say what it is: ${posteriorDrawn.label.slice(0, 120)}`,
      );
    }
    if (!(posteriorDrawn.lower > 0 && posteriorDrawn.upper > 0 && posteriorDrawn.sigma > 0)) {
      throw new Error(
        `the posterior maps painted ${posteriorDrawn.lower}/${posteriorDrawn.upper}/${posteriorDrawn.sigma} voxels`,
      );
    }
    if (posteriorDrawn.width !== 32 || posteriorDrawn.height !== 32) {
      throw new Error(
        `the posterior map is ${posteriorDrawn.width} x ${posteriorDrawn.height}, not 32 x 32`,
      );
    }
    if (!posteriorDrawn.distinct) {
      throw new Error('the lower, upper and sigma posterior maps are not distinct');
    }
    if (posteriorDrawn.mapSamples !== 2000) {
      throw new Error(
        `the posterior maps report ${posteriorDrawn.mapSamples} draws, not the 2000 the budget thins to`,
      );
    }

    // Back to the instrument view: the keyboard path and the exposure slider
    // below are the default view's controls.
    await client.send('Runtime.evaluate', {
      expression: `document.querySelector('[data-testid="view-instrument"]').click()`,
      returnByValue: true,
    });
    const backToLab = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 100; attempt += 1) {
          if (document.querySelector('select[data-testid="toys"]')) return true;
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return false;
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (!backToLab.result?.result?.value) {
      throw new Error('the Instrument view did not come back');
    }

    // The Observatory is a control, not a diagram. The slider is the path a
    // keyboard and a screen reader use, so it is the path this check drives:
    // the schematic must move, the redraw must be measured and inside 100 ms,
    // and the new position must be announced.
    const observatory = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const canvas = document.querySelector('[data-testid="observatory-scene"]');
        const slider = document.querySelector('.detector input[type="range"]');
        const readout = document.querySelector('[data-testid="observatory-ms"]');
        if (!canvas || !slider || !readout) return { found: false };
        const before = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
        const start = Number(canvas.dataset.detectorX);
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        setter.call(slider, String(start + 1.5));
        slider.dispatchEvent(new Event('input', { bubbles: true }));
        for (let attempt = 0; attempt < 150; attempt += 1) {
          await new Promise((resolve) => setTimeout(resolve, 100));
          const shifted = Number(canvas.dataset.detectorX) !== start;
          if (shifted && readout.dataset.redrawMs !== '') break;
        }
        const after = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
        let changed = 0;
        for (let i = 0; i < after.length; i += 1) if (before[i] !== after[i]) changed += 1;
        return {
          found: true,
          start,
          x: Number(canvas.dataset.detectorX),
          changed,
          ms: Number(readout.dataset.redrawMs),
          announced: document.querySelector('[data-testid="detector-announce"]')?.textContent ?? '',
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const shifted = observatory.result?.result?.value;
    if (!shifted?.found) {
      throw new Error('the page has no observatory\n' + diagnostics(client, logLines));
    }
    if (shifted.x === shifted.start) {
      throw new Error(`the detector slider left the detector at x=${String(shifted.start)}`);
    }
    if (!(shifted.changed > 100)) {
      throw new Error('moving the detector painted the same schematic');
    }
    if (!(shifted.ms > 0 && shifted.ms < 100)) {
      throw new Error(
        `the observatory redraw took ${String(shifted.ms)} ms (budget 100)`,
      );
    }
    if (!shifted.announced.includes(shifted.x.toFixed(2))) {
      throw new Error(`the detector move was not announced: ${shifted.announced}`);
    }

    // A shared URL is the whole state. The fragment is read and then the page is
    // reloaded from it: a codec that round-trips in memory but never reaches the
    // address bar would pass a hash check and fail here.
    await client.send('Network.enable');
    // The fragment is written from an effect, so give the move one frame to
    // reach the address bar before reading it back.
    await sleep(500);
    const shared = await client.send('Runtime.evaluate', {
      expression: 'location.hash',
      returnByValue: true,
    });
    const hash = shared.result?.result?.value ?? '';
    if (!hash.startsWith('#s=')) {
      throw new Error(`the page does not write a share fragment: ${JSON.stringify(hash)}`);
    }
    const carried = JSON.parse(Buffer.from(hash.slice(3), 'base64url').toString('utf8'));
    const carriedX = Number(
      /"p":\s*\[\s*(-?[\d.]+)/.exec(String(carried.scene))?.[1] ?? Number.NaN,
    );
    if (Math.abs(carriedX - shifted.x) > 1e-6) {
      throw new Error(
        `the share fragment carries the detector at ${String(carriedX)}, not ${shifted.x}`,
      );
    }
    await client.send('Page.reload', { ignoreCache: false });
    await sleep(1500);
    const restored = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const canvas = document.querySelector('[data-testid="observatory-scene"]');
          if (canvas && Number(canvas.dataset.detectorX) === ${shifted.x}) {
            return { found: true, x: Number(canvas.dataset.detectorX) };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        const canvas = document.querySelector('[data-testid="observatory-scene"]');
        return { found: false, x: canvas ? Number(canvas.dataset.detectorX) : null };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const sharedState = restored.result?.result?.value;
    if (!sharedState?.found) {
      throw new Error(
        `reloading the shared URL left the detector at ${String(sharedState?.x)}, ` +
          `not ${shifted.x}\n` +
          diagnostics(client, logLines),
      );
    }

    // Offline after a first visit: the shell, the module graph and the wasm core
    // are cached by the service worker, so the same URL still assembles the
    // operator. The status only reads "Assembled" when the pipeline ran, which
    // is the part a cached document alone cannot fake.
    await client.send('Network.emulateNetworkConditions', {
      offline: true,
      latency: 0,
      downloadThroughput: 0,
      uploadThroughput: 0,
    });
    await client.send('Page.reload', { ignoreCache: false });
    await sleep(1500);
    const offline = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 300; attempt += 1) {
          const status = document.querySelector('[data-testid="build-status"]');
          const heading = document.querySelector('h1');
          if (heading && status && status.textContent.startsWith('Assembled')) {
            return {
              found: true,
              controlled: Boolean(navigator.serviceWorker?.controller),
              status: status.textContent,
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return {
          found: false,
          controlled: Boolean(navigator.serviceWorker?.controller),
          status: document.querySelector('[data-testid="build-status"]')?.textContent ?? '',
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    await client.send('Network.emulateNetworkConditions', {
      offline: false,
      latency: 0,
      downloadThroughput: -1,
      uploadThroughput: -1,
    });
    const offlineLoad = offline.result?.result?.value;
    if (!offlineLoad?.found) {
      throw new Error(
        `the app did not load offline (controlled=${String(offlineLoad?.controlled)}, ` +
          `status: ${String(offlineLoad?.status).slice(0, 200)})\n` +
          diagnostics(client, logLines),
      );
    }

    // A reload with the store warm is what the cache exists for, and it is the
    // case the page used to pay in full: the first chain after a load rebuilt
    // all ten tasks, because an operator, its λ and its counts are worker state
    // rather than data. Those three are rebuilt now, at milliseconds each, so
    // this load should be the service worker's shell plus seven cache hits. The
    // budget separates that from a re-run of the chain — 7 s on this scene — and
    // is deliberately loose because a shared runner is not a controlled machine.
    const reloadStarted = performance.now();
    await client.send('Page.reload', { ignoreCache: false });
    let reloaded = '';
    for (let attempt = 0; attempt < 300; attempt += 1) {
      await sleep(100);
      const reply = await client.send('Runtime.evaluate', { expression, returnByValue: true });
      reloaded = reply.result?.result?.value ?? '';
      if (String(reloaded).startsWith('Assembled')) break;
    }
    const reloadMs = performance.now() - reloadStarted;
    if (!String(reloaded).startsWith('Assembled')) {
      throw new Error(
        `a warm reload never assembled (last status: ${JSON.stringify(reloaded)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (!(reloadMs < 6000)) {
      throw new Error(
        `a warm reload assembled in ${String(Math.round(reloadMs))} ms; the first chain ` +
          'should rebuild only the operator, λ and the counts and answer the rest from IndexedDB',
      );
    }

    // A return to an exposure already on screen must be answered from the store.
    // The pipeline is ten worker tasks including a 400-step chain and two hundred
    // toys, so a return that falls back to the worker costs several times what a
    // hit does; the whole point of the cache is that moving the slider away and
    // back is cheap. The budget is not a frame time — a shared runner is not a
    // controlled machine — it separates "answered from the store" from "re-ran
    // the pipeline", which on this scene differ by a factor of five or more.
    const returned = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const input = document.querySelector('.exposure input[type="range"]');
        const status = document.querySelector('[data-testid="build-status"]');
        if (!input || !status) return { found: false, stage: 'no slider' };
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        // The status line only changes when a chain commits, so it is the end
        // marker for both moves: a cached chain posts no worker message and a
        // reply would not be observable from here anyway.
        const settle = async (seconds) => {
          const before = status.textContent;
          setter.call(input, String(seconds));
          input.dispatchEvent(new Event('input', { bubbles: true }));
          for (let attempt = 0; attempt < 400; attempt += 1) {
            await new Promise((resolve) => setTimeout(resolve, 50));
            if (status.textContent !== before) return true;
          }
          return false;
        };
        const from = Number(input.value);
        const away = from + 600 <= Number(input.max) ? from + 600 : from - 600;
        if (!(await settle(away))) return { found: false, stage: 'away' };
        const started = performance.now();
        if (!(await settle(from))) return { found: false, stage: 'return' };
        return { found: true, ms: performance.now() - started, from, away };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const retraced = returned.result?.result?.value;
    if (!retraced?.found) {
      throw new Error(
        `moving the exposure away and back never settled (${String(retraced?.stage ?? 'no result')})\n` +
          diagnostics(client, logLines),
      );
    }
    if (!(retraced.ms > 0 && retraced.ms < 6000)) {
      throw new Error(
        `returning to ${String(retraced.from)} s took ${String(Math.round(retraced.ms))} ms; ` +
          'a cached return is about 1.5 s and a re-run of the pipeline is several times that',
      );
    }

    // A keyboard path is the last thing a pointer-driven check can see: every
    // control above was reached with a synthesised mouse event or a DOM call, so
    // a page that no tab key ever reaches would still pass all of them. Focus
    // emulation makes headless Chrome deliver key events to the page rather than
    // to a window that does not exist.
    await client.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    const press = async (key, code, keyCode, modifiers = 0, times = 1) => {
      for (let step = 0; step < times; step += 1) {
        await client.send('Input.dispatchKeyEvent', {
          type: 'rawKeyDown',
          key,
          code,
          windowsVirtualKeyCode: keyCode,
          nativeVirtualKeyCode: keyCode,
          modifiers,
        });
        await client.send('Input.dispatchKeyEvent', {
          type: 'keyUp',
          key,
          code,
          windowsVirtualKeyCode: keyCode,
          nativeVirtualKeyCode: keyCode,
          modifiers,
        });
        await sleep(25);
      }
    };
    // The recorder listens rather than polls: `activeElement` after each press
    // would miss a stop that received focus and moved on inside the same task.
    await client.send('Runtime.evaluate', {
      expression: `(() => {
        window.__focus = [];
        document.addEventListener('focusin', (event) => {
          const el = event.target;
          window.__focus.push({
            tag: el.tagName.toLowerCase(),
            testid: el.dataset?.testid ?? '',
            type: el.getAttribute?.('type') ?? '',
            text: (el.textContent ?? '').trim().slice(0, 40),
            attached: document.contains(el),
          });
        }, true);
        return true;
      })()`,
      returnByValue: true,
    });
    await press('Tab', 'Tab', 9, 0, 40);
    const travelled = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const active = document.activeElement;
        return {
          stops: window.__focus,
          atEnd: {
            tag: active?.tagName.toLowerCase() ?? 'none',
            attached: active ? document.contains(active) && active !== document.body : false,
          },
        };
      })()`,
      returnByValue: true,
    });
    const keyboard = travelled.result?.result?.value;
    const stops = keyboard?.stops ?? [];
    const detached = stops.filter((stop) => !stop.attached || stop.tag === 'body');
    if (detached.length > 0) {
      throw new Error(
        `focus landed on ${detached.length} detached or body stops: ` +
          `${JSON.stringify(detached.slice(0, 3))}`,
      );
    }
    // The three kinds of control the path has to cross. A sequence that never
    // reaches one of them is a path that stops short, even if it is long.
    const reachedRange = stops.some((stop) => stop.tag === 'input' && stop.type === 'range');
    const reachedButton = stops.some((stop) => stop.tag === 'button');
    const reachedSelect = stops.some((stop) => stop.tag === 'select');
    if (!(reachedRange && reachedButton && reachedSelect)) {
      throw new Error(
        `the tab path reaches range=${reachedRange}, button=${reachedButton}, ` +
          `select=${reachedSelect}; it must cross all three`,
      );
    }
    // Where a fixed-length walk ends is not a property of the page: the page has
    // a handful of stops, so forty Tabs spend most of their time in the browser's
    // own chrome and can come back to rest outside the document. That is the
    // browser, not a failure, so the retrace starts from wherever the walk left
    // off, stepping back into the page if it has to.
    const focused = async () => {
      const seen = await client.send('Runtime.evaluate', {
        expression: `(() => {
          const el = document.activeElement;
          return {
            tag: el?.tagName.toLowerCase() ?? 'none',
            testid: el?.dataset?.testid ?? '',
            text: (el?.textContent ?? '').trim().slice(0, 40),
            attached: el ? document.contains(el) && el !== document.body : false,
          };
        })()`,
        returnByValue: true,
      });
      return seen.result?.result?.value;
    };
    // Reversibility: Shift+Tab then Tab must land back on the same control. A
    // path that only moves forward would pass the sequence and fail this. The
    // anchor is a control in the middle of the path rather than wherever the
    // walk stopped: a fixed count spends part of itself in the browser's own
    // chrome, so the landing point says nothing about the page, while the toys
    // select has a control on either side of it.
    const anchored = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const anchor = document.querySelector('select[data-testid="toys"]');
        if (!anchor) return false;
        anchor.focus();
        return document.activeElement === anchor;
      })()`,
      returnByValue: true,
    });
    if (!anchored.result?.result?.value) {
      throw new Error('the page has no toys select to anchor the keyboard path');
    }
    const last = await focused();
    await press('Tab', 'Tab', 9, 8, 1);
    const previous = await focused();
    await press('Tab', 'Tab', 9, 0, 1);
    const again = await focused();
    // The whole descriptor, not just the tag: two adjacent buttons share a tag,
    // and a path that skipped one of them would pass a tag-level comparison.
    const same = (a, b) => a?.tag === b.tag && a?.testid === b.testid && a?.text === b.text;
    if (!last.attached || !previous.attached || !same(again, last)) {
      throw new Error(
        `Shift+Tab then Tab did not retrace the path: last ${JSON.stringify(last)}, ` +
          `Shift+Tab went to ${JSON.stringify(previous)} and Tab returned ${JSON.stringify(again)}`,
      );
    }
    // And the control must *do* something from the keyboard. ArrowRight on the
    // exposure slider is the smallest real path: a range that only responds to
    // `input` events from a mouse would leave its value where it was.
    const operated = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        const slider = document.querySelector('.exposure input[type="range"]');
        if (!slider) return { found: false };
        const output = slider.closest('label')?.querySelector('output');
        slider.focus();
        const before = slider.value;
        const readout = output?.textContent ?? '';
        return { found: true, before, readout, low: Number(slider.min) };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const slider = operated.result?.result?.value;
    if (!slider?.found) {
      throw new Error('the page has no exposure slider to drive by keyboard');
    }
    await press('ArrowRight', 'ArrowRight', 39, 0, 1);
    const shiftedExposure = await client.send('Runtime.evaluate', {
      expression: `(() => {
        const slider = document.querySelector('.exposure input[type="range"]');
        return { after: slider.value, readout: slider.closest('label')?.querySelector('output')?.textContent ?? '' };
      })()`,
      returnByValue: true,
    });
    const exposureMoved = shiftedExposure.result?.result?.value;
    if (!(Number(exposureMoved.after) > Number(slider.before))) {
      throw new Error(
        `ArrowRight left the exposure at ${exposureMoved.after} (was ${slider.before})`,
      );
    }
    if (exposureMoved.readout === slider.readout) {
      throw new Error(
        `the exposure output still reads ${JSON.stringify(exposureMoved.readout)} after the keypress`,
      );
    }

    // #23's last criterion is a frame rate on real hardware: a desktop at 60 fps
    // and a mid-range phone at 30. Headless Chrome cannot answer that — software
    // rendering here measures the sample's cost, not a GPU's — so the page ships
    // a recorder a reader can run on the hardware in question. What this check
    // can prove is that the recorder exists, runs the frames it promises and
    // reports them, so the number someone pastes back is a measurement rather
    // than a caption.
    const perfUrl = `${url}${url.includes('?') ? '&' : '?'}perf=1`;
    await client.send('Page.navigate', { url: perfUrl });
    const recorded = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 400; attempt += 1) {
          const node = document.querySelector('[data-testid="rain-perf"]');
          if (node) {
            return {
              found: true,
              frames: Number(node.dataset.frames),
              p50: Number(node.dataset.p50),
              p95: Number(node.dataset.p95),
              gap50: Number(node.dataset.gapP50),
              gap95: Number(node.dataset.gapP95),
              renderer:
                document.querySelector('[data-testid="rain3d"]')?.dataset.renderer ?? '',
              text: node.textContent ?? '',
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return {
          found: false,
          status: document.querySelector('[data-testid="build-status"]')?.textContent ?? '',
          host: Boolean(document.querySelector('[data-testid="rain3d"]')),
          complete: document.querySelector('[data-testid="rain3d"]')?.dataset.complete ?? '',
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const perfRun = recorded.result?.result?.value;
    if (!perfRun?.found) {
      throw new Error(
        `?perf=1 never reported a frame cost (rain3d present=${String(perfRun?.host)}, ` +
          `complete=${String(perfRun?.complete)}, status: ${String(perfRun?.status).slice(0, 200)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (perfRun.frames !== 180) {
      throw new Error(`the device recorder drew ${String(perfRun.frames)} frames, not 180`);
    }
    if (!(perfRun.p50 > 0 && perfRun.p95 >= perfRun.p50 && perfRun.gap50 > 0)) {
      throw new Error(
        `the device recorder reported paint p50 ${String(perfRun.p50)}, p95 ${String(
          perfRun.p95,
        )}, gap p50 ${String(perfRun.gap50)}`,
      );
    }
    if (!perfRun.text.includes('#23')) {
      throw new Error(`the recorder does not say where its number goes: ${perfRun.text.slice(0, 160)}`);
    }

    // A runner's frame cost is recorded and not enforced. A shared runner is not
    // a controlled machine, so a threshold here would measure the fleet rather
    // than the commit; one appended line per run is what turns those numbers
    // into a series someone can read a trend out of.
    if (process.env.PERF_RECORD) {
      const record = process.env.PERF_RECORD;
      mkdirSync(path.dirname(record), { recursive: true });
      appendFileSync(
        record,
        `${JSON.stringify({
          at: new Date().toISOString(),
          runner: process.env.RUNNER_NAME ?? '',
          commit: process.env.GITHUB_SHA ?? '',
          renderer: perfRun.renderer,
          frames: perfRun.frames,
          paintP50Ms: perfRun.p50,
          paintP95Ms: perfRun.p95,
          gapP50Ms: perfRun.gap50,
          gapP95Ms: perfRun.gap95,
        })}\n`,
      );
      console.log(
        `perf: paint p50 ${String(perfRun.p50)} ms, p95 ${String(perfRun.p95)} ms, ` +
          `gap ${String(perfRun.gap50)} ms on ${perfRun.renderer || 'this renderer'}`,
      );
    }

    // The 2D fallback is the branch a browser without WebGL takes, and the
    // capability probe makes it unreachable in this harness — so the probe is
    // forced to fail. `getContext` is replaced before any module runs, which is
    // the same answer a device without the context gives; if the fallback were
    // dead code the sample would simply have no picture, and the assertion is
    // that it has one.
    await client.send('Page.addScriptToEvaluateOnNewDocument', {
      source: `(() => {
        const original = HTMLCanvasElement.prototype.getContext;
        HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
          if (String(kind).startsWith('webgl')) return null;
          return original.call(this, kind, ...rest);
        };
      })();`,
    });
    await client.send('Page.navigate', { url });
    // `complete` is also true before the sample arrives — the empty view finishes
    // at once — so the wait has to be for a drawn track, which is what the
    // fallback is being asked to produce.
    const degraded = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 400; attempt += 1) {
          const canvas = document.querySelector('canvas[data-testid="rain"]');
          if (canvas && canvas.dataset.complete === 'true' && Number(canvas.dataset.drawn) > 0) {
            const node = document.querySelector('[data-testid="rain-fallback"]');
            const bannerInfo = node
              ? { kind: node.dataset.rendererKind, text: node.textContent ?? '' }
              : null;
            const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
            let lit = 0;
            for (let i = 0; i < pixels.length; i += 4) if (pixels[i + 3] > 0) lit += 1;
            return {
              found: true,
              geometry: Boolean(document.querySelector('[data-testid="rain3d"]')),
              drawn: Number(canvas.dataset.drawn),
              survivors: Number(canvas.dataset.survivors),
              lit,
              width: canvas.width,
              height: canvas.height,
              banner: bannerInfo,
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return {
          found: false,
          geometry: Boolean(document.querySelector('[data-testid="rain3d"]')),
          rain: Boolean(document.querySelector('canvas[data-testid="rain"]')),
          status: document.querySelector('[data-testid="build-status"]')?.textContent ?? '',
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const fallback = degraded.result?.result?.value;
    if (!fallback?.found) {
      throw new Error(
        `without WebGL the rain never finished (canvas=${String(fallback?.rain)}, ` +
          `status: ${String(fallback?.status).slice(0, 200)})\n` +
          diagnostics(client, logLines),
      );
    }
    if (fallback.geometry) {
      throw new Error('a WebGL canvas was drawn even though the probe refused a context');
    }
    if (fallback.width !== 32 || fallback.height !== 32) {
      throw new Error(
        `the fallback rain canvas is ${fallback.width} x ${fallback.height}, not the 32 x 32 grid`,
      );
    }
    if (!(fallback.lit > 0)) {
      throw new Error('the fallback rain canvas never painted a track');
    }
    if (!(fallback.drawn > 0) || fallback.drawn !== fallback.survivors) {
      throw new Error(
        `the fallback drew ${String(fallback.drawn)} of ${String(fallback.survivors)} tracks`,
      );
    }
    if (
      !fallback.banner ||
      fallback.banner.kind !== 'canvas2d' ||
      !fallback.banner.text.includes('2D pixels')
    ) {
      throw new Error(
        `the 2D fallback banner is missing or wrong: ${JSON.stringify(fallback.banner)}`,
      );
    }

    // The last rung of the chain: no WebGL, and no 2D context for the rain
    // canvas either. The sample is drawn once as static SVG segments, which is
    // what a browser that can lay out but not draw still shows. `getContext` is
    // patched for that one canvas so the rest of the page keeps its own, which
    // is also the difference between testing this rung and testing the page with
    // every canvas broken.
    await client.send('Page.addScriptToEvaluateOnNewDocument', {
      source: `(() => {
        const original = HTMLCanvasElement.prototype.getContext;
        HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
          const name = String(kind);
          if (name.startsWith('webgl')) return null;
          if (name === '2d' && this.dataset && this.dataset.testid === 'rain') return null;
          return original.call(this, kind, ...rest);
        };
      })();`,
    });
    await client.send('Page.navigate', { url });
    const staticRun = await client.send('Runtime.evaluate', {
      expression: `(async () => {
        for (let attempt = 0; attempt < 400; attempt += 1) {
          const node = document.querySelector('[data-testid="rain-static"]');
          if (node && Number(node.dataset.tracks) > 0) {
            const bannerNode = document.querySelector('[data-testid="rain-fallback"]');
            const bannerInfo = bannerNode
              ? { kind: bannerNode.dataset.rendererKind, text: bannerNode.textContent ?? '' }
              : null;
            return {
              found: true,
              tracks: Number(node.dataset.tracks),
              lines: node.querySelectorAll('line').length,
              geometry: Boolean(document.querySelector('[data-testid="rain3d"]')),
              canvas: Boolean(document.querySelector('canvas[data-testid="rain"]')),
              banner: bannerInfo,
            };
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
        return {
          found: false,
          rain: Boolean(document.querySelector('canvas[data-testid="rain"]')),
          status: document.querySelector('[data-testid="build-status"]')?.textContent ?? '',
        };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    const lastResort = staticRun.result?.result?.value;
    if (!lastResort?.found) {
      throw new Error(
        `with no WebGL and no 2D context the rain drew no static lines (canvas=${String(
          lastResort?.rain,
        )}, status: ${String(lastResort?.status).slice(0, 200)})\n` + diagnostics(client, logLines),
      );
    }
    if (lastResort.geometry) {
      throw new Error('the 3D chunk was drawn with no WebGL context available');
    }
    if (lastResort.canvas) {
      throw new Error('the rain canvas stayed mounted after its context was refused');
    }
    if (lastResort.lines !== lastResort.tracks) {
      throw new Error(
        `the static rung reports ${String(lastResort.tracks)} tracks but draws ${String(
          lastResort.lines,
        )} lines`,
      );
    }
    if (
      !lastResort.banner ||
      lastResort.banner.kind !== 'static' ||
      !lastResort.banner.text.includes('static lines')
    ) {
      throw new Error(
        `the static fallback banner is missing or wrong: ${JSON.stringify(lastResort.banner)}`,
      );
    }

    client.close();
    return `${text} [share restored x ${sharedState.x}] [offline ${offlineLoad.controlled ? 'controlled' : 'cached'}] [indexeddb records: ${records}] [canvas 32x32, ${drawn.lit} lit] [scan 32x32, distinct] [lee ${calibrated.toys} toys, p ${calibrated.globalP}] [window moved, ${windowed.changed} bytes] [curve ${curveDrawn.points} points] [model ${curveDrawn.model === 'model' ? `${curveDrawn.modelPoints} points` : 'none'}] [band ${curveDrawn.bandPoints} points] [toys stop ${curveDrawn.toysMark}σ] [srt ${String(trace.windows)} windows, ${String(trace.crossing)}]  [toys 50, ${retuned.ms}] [mcmc ${mcmc.ms.toFixed(0)} ms, R̂ ${mcmc.rHat}] [rain ${drew.kind === 'webgl' ? `${String(drew.drawn)} tracks in WebGL, ${String(drew.frameMs)} ms paint/frame on ${String(drew.renderer)}, cadence ${String(drew.intervalMs)} ms` : `${String(drew.lit)} px, ${String(drew.frameMs)} ms/frame`} over ${String(drew.frames)} frames] [detector x ${shifted.start}→${shifted.x}, redraw ${String(shifted.ms)} ms, ${String(shifted.changed)} bytes] [warm reload ${(reloadMs / 1000).toFixed(1)} s] [return ${String(retraced.from)}→${String(retraced.away)}→${String(retraced.from)} s in ${(retraced.ms / 1000).toFixed(1)} s] [keyboard ${stops.length} stops, slider ${slider.before}→${exposureMoved.after}] [perf ${perfRun.frames} frames, paint p50 ${perfRun.p50} / p95 ${perfRun.p95} ms, gap ${perfRun.gap50} ms] [fallback 2D ${fallback.lit} px, ${fallback.drawn}/${fallback.survivors} tracks] [static ${lastResort.lines} lines] [detect ${detect.peakZ.toFixed(2)}σ, p ${detect.globalP}, ${detect.toys} toys, ${detect.points} points] [design ${designBefore.candidates}→${designAfter.candidates} candidates, ${designAfter.bars} bars, greedy ${designAfter.order.join('>')}] [psf voxel ${psfBefore.voxel}→${psfAfter.voxel}, peak ${psfBefore.peak}→${psfAfter.peak}, ${psfAfter.lit} lit, rose ${psfAfter.roseBins} bins] [posterior ${posteriorDrawn.variables} params, ${posteriorDrawn.cornerSamples} draws, ${posteriorDrawn.circles} points, maps ${posteriorDrawn.lower}/${posteriorDrawn.upper}/${posteriorDrawn.sigma} lit, distinct] [wasm ${loadedModule.module}] [renderers WebGL2 fallback → 2D → static, banners pinned]`;
  } finally {
    chrome.kill();
    // A killed Chrome can leave a renderer holding the inherited stderr pipe,
    // and on Windows that keeps Node's loop alive after the result is printed.
    // Release the handles rather than waiting for processes this script no
    // longer needs.
    chrome.stderr?.destroy();
    chrome.unref();
    stopPreview();
    try {
      rmSync(profile, { recursive: true, force: true });
    } catch {
      // Chrome may still hold a file; the temp directory is not worth retrying.
    }
  }
}

// Exit once the line is flushed. A killed headless Chrome can leave a renderer
// holding the stderr pipe it inherited, and waiting for that process to die is
// how a one-shot check hangs after it already has its answer -- which reads as a
// timeout in CI even though the round trip passed. The write callback runs after
// the pipe has taken the bytes, so exiting there loses nothing.
try {
  const text = await main();
  process.stdout.write(`browser round trip: ${text}\n`, () => process.exit(0));
} catch (error) {
  process.stderr.write(`browser round trip FAILED: ${error.message}\n`, () => process.exit(1));
}
