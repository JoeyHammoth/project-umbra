#!/usr/bin/env node
/**
 * Generates the README banner and the repository social preview.
 *
 * Both are committed, not fetched: a badge host that goes down must not take the
 * README's header with it. The design is the site's own: amber instrument light
 * on a near-black bench, a faint grid, and muon tracks crossing it at an angle.
 *
 * Run from the repository root:
 *
 *   node tools/make-banner.mjs
 *
 * It writes:
 *
 *   .github/assets/banner-dark.svg     README, dark theme
 *   .github/assets/banner-light.svg    README, light theme
 *   .github/assets/social-preview.png  1280 x 640, upload by hand in Settings
 *
 * The PNG step needs Chrome and is skipped when `CHROME_PATH` and the usual
 * locations all fail; the SVGs are always written. Text contrast is asserted
 * before anything is written, so a palette change that breaks AA fails here
 * rather than on GitHub.
 */

import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const OUT = path.join('.github', 'assets');

const SANS =
  "ui-sans-serif, system-ui, -apple-system, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif";
const MONO =
  "ui-monospace, SFMono-Regular, Menlo, Consolas, 'Liberation Mono', monospace";

/** Starting values, not a validated brand palette: the checks below decide. */
const PALETTES = {
  dark: {
    bg: '#08090d',
    panel: '#101319',
    fg: '#e8edf5',
    muted: '#8b98ab',
    accent: '#f2c14e',
    accent2: '#6fb3d6',
    rule: '#1d2430',
  },
  light: {
    bg: '#fbfaf6',
    panel: '#ffffff',
    fg: '#16181d',
    muted: '#4f5663',
    accent: '#9a5b00',
    accent2: '#1f6f8b',
    rule: '#e2ded4',
  },
};

const TITLE = 'UMBRA';
const TAGLINE = 'An interactive muon-tomography observatory';
const FOOTER = 'forward model · reconstruction · look-elsewhere statistics · detector placement';

const esc = (text) => text.replace(/[<>&"']/g, (c) => `&#${c.charCodeAt(0)};`);

// WCAG 2.x relative luminance and contrast.
const linear = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const luminance = (hex) => {
  const n = Number.parseInt(hex.slice(1), 16);
  return (
    0.2126 * linear((n >> 16) & 255) +
    0.7152 * linear((n >> 8) & 255) +
    0.0722 * linear(n & 255)
  );
};
const contrast = (a, b) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

function assertContrast(scheme) {
  const p = PALETTES[scheme];
  const checks = [
    ['fg/bg', contrast(p.fg, p.bg), 4.5],
    ['muted/bg', contrast(p.muted, p.bg), 4.5],
    ['accent/bg', contrast(p.accent, p.bg), 3],
    ['accent2/bg', contrast(p.accent2, p.bg), 3],
  ];
  for (const [name, got, min] of checks) {
    if (got < min) throw new Error(`${scheme}: ${name} contrast ${got.toFixed(2)} < ${min}`);
  }
}

/** Deterministic draws, so a regenerated banner does not churn in git. */
function rng(seed) {
  return () => (seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32;
}

/**
 * Muon tracks: a diagonal family, because that is what the data is.
 *
 * Drawn behind the title column only, at low opacity, so the text stays the
 * thing the eye lands on.
 */
function tracks(p, w, h) {
  const random = rng(7);
  const lines = [];
  for (let i = 0; i < 26; i += 1) {
    const x = w * 0.52 + random() * w * 0.48;
    const y = random() * h * 0.9;
    const run = 40 + random() * 210;
    const drop = run * (0.45 + random() * 0.35);
    const colour = random() > 0.72 ? p.accent2 : p.accent;
    lines.push(
      `<path d="M${x.toFixed(1)} ${y.toFixed(1)}L${(x + run).toFixed(1)} ${(y + drop).toFixed(1)}" ` +
        `stroke="${colour}" stroke-width="${(0.8 + random() * 1.4).toFixed(1)}" ` +
        `stroke-opacity="${(0.14 + random() * 0.4).toFixed(2)}"/>`,
    );
  }
  return lines.join('');
}

/** A faint bench grid: the instrument's own surface, not decoration. */
function grid(p, w, h) {
  const step = 32;
  const columns = [];
  for (let x = step; x < w; x += step) {
    columns.push(`<path d="M${x} 0V${h}" stroke="${p.rule}" stroke-opacity=".5"/>`);
  }
  for (let y = step; y < h; y += step) {
    columns.push(`<path d="M0 ${y}H${w}" stroke="${p.rule}" stroke-opacity=".5"/>`);
  }
  return columns.join('');
}

function banner(scheme, w = 1280, h = 320) {
  assertContrast(scheme);
  const p = PALETTES[scheme];
  const x = 80;
  const room = w - 2 * x;
  const titleSize = Math.round(Math.min(h * 0.34, (w * 0.3) / (TITLE.length * 0.62)));
  const tagSize = Math.round(Math.min(h * 0.083, room / (TAGLINE.length * 0.52)));
  // Monospace advance is about 0.62 em; cap by width so the line cannot run off
  // the card when the banner is rendered at the taller social size.
  const footSize = Math.round(Math.min(h * 0.045, room / (FOOTER.length * 0.62)));


  return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${esc(`${TITLE}: ${TAGLINE}`)}">
<defs>
  <radialGradient id="glow" cx="78%" cy="18%" r="72%">
    <stop offset="0" stop-color="${p.accent}" stop-opacity=".22"/>
    <stop offset="1" stop-color="${p.accent}" stop-opacity="0"/>
  </radialGradient>
  <linearGradient id="rule" x1="0" x2="1">
    <stop offset="0" stop-color="${p.accent}" stop-opacity=".9"/>
    <stop offset="1" stop-color="${p.accent}" stop-opacity="0"/>
  </linearGradient>
</defs>
<rect width="${w}" height="${h}" fill="${p.bg}"/>
${grid(p, w, h)}
${tracks(p, w, h)}
<rect width="${w}" height="${h}" fill="url(#glow)"/>
<text x="${x}" y="${Math.round(h * 0.44)}" font-family="${SANS}" font-size="${titleSize}" font-weight="700" letter-spacing="2" fill="${p.fg}">${esc(TITLE)}</text>
<rect x="${x + 2}" y="${Math.round(h * 0.52)}" width="${Math.round(w * 0.34)}" height="2" fill="url(#rule)"/>
<text x="${x}" y="${Math.round(h * 0.68)}" font-family="${SANS}" font-size="${tagSize}" fill="${p.muted}">${esc(TAGLINE)}</text>
<text x="${x}" y="${Math.round(h * 0.85)}" font-family="${MONO}" font-size="${footSize}" fill="${p.accent2}" letter-spacing="0.6">${esc(FOOTER)}</text>
</svg>`;
}

/** The social card is the banner's design at GitHub's 2:1 preview size. */
function social(scheme) {
  return banner(scheme, 1280, 640);
}

function chromePath() {
  const candidates = [
    process.env.CHROME_PATH,
    'C:/Program Files/Google/Chrome/Application/chrome.exe',
    'C:/Program Files (x86)/Google/Chrome/Application/chrome.exe',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    'google-chrome',
    'chrome',
  ].filter(Boolean);
  return candidates.find((candidate) => existsSync(candidate)) ?? null;
}

mkdirSync(OUT, { recursive: true });
for (const scheme of ['dark', 'light']) {
  writeFileSync(path.join(OUT, `banner-${scheme}.svg`), banner(scheme));
}

const cardPath = path.join(OUT, 'social-preview.svg');
writeFileSync(cardPath, social('dark'));

const chrome = chromePath();
if (!chrome) {
  console.log('social-preview.svg written; set CHROME_PATH to render the PNG.');
} else {
  const png = path.join(OUT, 'social-preview.png');
  const profile = path.join(tmpdir(), `umbra-banner-${process.pid}`);
  execFileSync(
    chrome,
    [
      '--headless=new',
      '--disable-gpu',
      '--hide-scrollbars',
      '--force-device-scale-factor=1',
      '--window-size=1280,640',
      `--user-data-dir=${profile}`,
      `--screenshot=${path.resolve(png)}`,
      `file:///${path.resolve(cardPath).replaceAll('\\', '/')}`,
    ],
    { stdio: 'ignore' },
  );
  console.log(`wrote ${png}`);
}

console.log(
  `wrote ${path.join(OUT, 'banner-dark.svg')} and ${path.join(OUT, 'banner-light.svg')}`,
);
