#!/usr/bin/env node
/**
 * The deployed site still assembles.
 *
 * `check:browser` proves this tree builds and runs; this proves the bytes on the
 * public URL, which is what a visitor actually gets. A Pages outage, a deploy
 * that published a half build, a base path that stopped matching the
 * project-site URL and a wasm core that 404s all pass the gates and fail here.
 * It is scheduled rather than per-PR because nothing in a pull request changes
 * what is deployed.
 *
 * Usage:
 *   node scripts/check-live.mjs [url]
 *
 * Only Chrome and Node's built-ins are used, so there is no install step.
 */

import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const url = process.argv[2] ?? 'https://joeyhammoth.github.io/project-umbra/';
const profile = mkdtempSync(path.join(tmpdir(), 'umbra-live-'));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
/** Chrome's own stderr, so a launch that never listens says why. */
const launchLog = [];

/**
 * The status line the page writes when the pipeline ran, with its numbers.
 *
 * A page that loaded but whose worker never answered leaves the line on
 * "Assembling", and a page served from the wrong base path leaves it there too,
 * because the module graph or the core would 404. Matching the counts as well
 * means a page that printed "Assembled" without a field cannot pass.
 */
const ASSEMBLED =
  /^Assembled (\d+) rays × (\d+) voxels, (\d+) non-zero path lengths · λ Float32Array\((\d+)\) · counts Uint32Array\((\d+)\), (\d+) events · ρ Float32Array\((\d+)\)/;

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
  throw new Error(`no Chrome found; set CHROME_PATH (tried: ${candidates.join(', ')})`);
}

/**
 * The DevTools endpoint Chrome reports, whatever port it bound.
 *
 * Read from the log rather than assumed: a port that another browser instance
 * half-holds makes Chrome bind `[::1]` or fall back, and a check that hard-codes
 * `127.0.0.1:9222` then finds nothing while the browser is running perfectly.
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
        message.params.args.map((arg) => arg.value ?? arg.description ?? '').join(' '),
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
  const isRoot = (process.getuid?.() ?? null) === 0;
  const chrome = spawn(
    chromePath,
    [
      '--headless=new',
      // The assembly check is about the worker and the core, not a canvas:
      // software rendering keeps a GPU-less runner honest and fast.
      '--disable-gpu',
      '--no-first-run',
      '--no-default-browser-check',
      ...(isRoot ? ['--no-sandbox'] : []),
      // Port 0: the browser picks a free one and reports it, so a stale socket
      // cannot decide whether this check passes.
      '--remote-debugging-port=0',
      `--user-data-dir=${profile}`,
      'about:blank',
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] },
  );
  // Read stderr: an unread pipe eventually blocks the browser, and a launch
  // that never listens is otherwise a bare "no page target".
  chrome.stderr.on('data', (chunk) => {
    for (const line of String(chunk).split('\n')) {
      if (line.trim()) launchLog.push(line.trim());
    }
  });

  try {
    const target = await pageTarget(await devtoolsUrl());
    const client = connect(target.webSocketDebuggerUrl);
    await client.open;
    await client.send('Runtime.enable');
    await client.send('Page.enable');
    await client.send('Page.navigate', { url });

    // A cold Pages cache plus a 445 KiB core is seconds, not minutes; the bound
    // is generous so a slow link is a pass and a page that never assembles is a
    // failure rather than a timeout at the wrong layer.
    let status = '';
    for (let attempt = 0; attempt < 360; attempt += 1) {
      const reply = await client.send('Runtime.evaluate', {
        expression: `document.querySelector('[data-testid="build-status"]')?.textContent ?? ''`,
        returnByValue: true,
      });
      status = reply.result?.result?.value ?? '';
      if (status.startsWith('Assembled')) break;
      if (/\b(failed|refused|error)\b/i.test(status)) break;
      await sleep(500);
    }

    const match = ASSEMBLED.exec(status);
    if (!match) {
      const problems = client.consoleLines.map((line) => `  console: ${line}`).join('\n');
      throw new Error(
        `${url} did not assemble (last status: ${JSON.stringify(status)})\n${problems}`,
      );
    }

    console.log(
      `live: ${match[1]} rays × ${match[2]} voxels, ${match[6]} events, ` +
        `ρ Float32Array(${match[7]}) — the deployed page assembles`,
    );
    client.close();
  } finally {
    chrome.kill();
    // A piped stderr holds the event loop open after the browser is killed, and
    // killing the parent leaves its children briefly alive with the pipe; a
    // one-shot check that hangs after printing its result is worse than one
    // that fails.
    chrome.stderr?.destroy();
    chrome.unref();
  }
}

main().then(
  () => process.exit(0),
  (error) => {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  },
);
