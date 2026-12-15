/**
 * Checks the links in the repository's Markdown files.
 *
 * By default it checks **relative** links only, reading the checkout and making
 * no network request, so a pull request cannot fail because someone else's
 * server is down (docs/adr/0004-docs-link-check.md). With `--external` it
 * checks the `http(s)` links instead; that mode is for the weekly schedule and
 * is never part of the merge gate.
 *
 * Two rules that are specific to this repository:
 *
 * - Inside `docs/wiki/` a bare page name (`[FAQ](FAQ)`) is rewritten by GitHub
 *   to `<name>.md`, so the checker resolves it the same way.
 * - Fenced code blocks are skipped: a link-looking string in an example is an
 *   example, not a link.
 *
 * Usage:
 *   node tools/check-links.mjs             # relative links in tracked Markdown
 *   node tools/check-links.mjs --external  # external links in tracked Markdown
 *   node tools/check-links.mjs a.md b.md   # specific files (used by the tests)
 */

import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const external = args.includes('--external');
const fileArgs = args.filter((arg) => !arg.startsWith('--'));

const SCHEME = /^[a-z][a-z0-9+.-]*:/i;
const FENCE = /^\s*(```|~~~)/;

/** The tracked Markdown files, or the files named on the command line. */
function markdownFiles() {
  if (fileArgs.length > 0) return fileArgs.map((file) => path.resolve(file));
  const listed = execFileSync('git', ['ls-files', '-z', '--', '*.md'], {
    cwd: root,
    encoding: 'utf8',
  });
  return listed
    .split('\0')
    .filter(Boolean)
    .map((file) => path.join(root, file));
}

/** Every link target in one file, with its 1-based line number. */
function linksIn(text) {
  const links = [];
  let fenced = false;
  let fenceMarker = '';
  const lines = text.split(/\r?\n/);
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    const fence = FENCE.exec(line);
    if (fence) {
      if (!fenced) {
        fenced = true;
        fenceMarker = fence[1];
      } else if (fence[1] === fenceMarker) {
        fenced = false;
      }
      continue;
    }
    if (fenced) continue;

    // Inline code spans hold prose about links, not links (e.g. the ADR that
    // specifies the wiki rewrite quotes `[FAQ](FAQ)`). Strip them first.
    const prose = line.replace(/`[^`]*`/g, '');
    // Inline links and images: `[text](target "optional title")`.
    const inline = /!?\[[^\]]*\]\(\s*<?([^)\s>]+)>?(?:\s+(?:"[^"]*"|'[^']*'))?\s*\)/g;
    for (const match of prose.matchAll(inline)) {
      links.push({ line: index + 1, target: match[1] });
    }
    // Reference definitions: `[id]: target`.
    const reference = /^\s*\[[^\]]+\]:\s*<?([^\s>]+)>?/.exec(prose);
    if (reference) {
      links.push({ line: index + 1, target: reference[1] });
    }
  }
  return links;
}

/** Whether a target is a relative path in this checkout (not an anchor or URL). */
function isRelative(target) {
  if (target === '' || target.startsWith('#')) return false;
  if (target.startsWith('//') || SCHEME.test(target)) return false;
  return true;
}

/** Resolves one relative link from a Markdown file to a path on disk. */
function resolveTarget(file, target) {
  const withoutFragment = target.split('#')[0].split('?')[0];
  if (withoutFragment === '') return { ok: true, resolved: file };
  let decoded = withoutFragment;
  try {
    decoded = decodeURIComponent(withoutFragment);
  } catch {
    // A malformed escape is reported through the normal missing-path message.
  }
  const relativeToFile = decoded.startsWith('/')
    ? path.join(root, decoded.slice(1))
    : path.resolve(path.dirname(file), decoded);
  if (existsSync(relativeToFile)) return { ok: true, resolved: relativeToFile };

  // GitHub rewrites a bare page name inside docs/wiki/ to `<name>.md`.
  const wikiDir = path.join(root, 'docs', 'wiki');
  const isWikiPage = path.dirname(path.resolve(file)) === wikiDir;
  if (
    isWikiPage &&
    !decoded.includes('/') &&
    !path.extname(decoded) &&
    !decoded.startsWith('.')
  ) {
    const withExtension = `${relativeToFile}.md`;
    if (existsSync(withExtension)) return { ok: true, resolved: withExtension };
  }
  return { ok: false, resolved: relativeToFile };
}

function checkRelative(files) {
  let checked = 0;
  const broken = [];
  for (const file of files) {
    const text = readFileSync(file, 'utf8');
    for (const link of linksIn(text)) {
      if (!isRelative(link.target)) continue;
      checked += 1;
      const result = resolveTarget(file, link.target);
      if (!result.ok) {
        broken.push({
          file: path.relative(root, file),
          line: link.line,
          target: link.target,
          resolved: path.relative(root, result.resolved),
        });
      }
    }
  }
  for (const item of broken) {
    console.error(
      `${item.file}:${item.line}: broken link "${item.target}" (no ${item.resolved})`,
    );
  }
  console.log(
    `checked ${checked} relative links in ${files.length} files: ${broken.length} broken`,
  );
  return broken.length === 0;
}

async function checkExternal(files) {
  const urls = new Map();
  for (const file of files) {
    const text = readFileSync(file, 'utf8');
    for (const link of linksIn(text)) {
      if (!/^https?:\/\//i.test(link.target)) continue;
      if (!urls.has(link.target)) urls.set(link.target, []);
      urls.get(link.target).push(`${path.relative(root, file)}:${link.line}`);
    }
  }
  const entries = [...urls.entries()];
  console.log(`checking ${entries.length} external links from ${files.length} files`);

  async function probe(url) {
    for (let attempt = 0; attempt < 2; attempt += 1) {
      try {
        const response = await fetch(url, {
          method: 'GET',
          redirect: 'follow',
          signal: AbortSignal.timeout(15000),
          headers: { 'user-agent': 'umbra-link-check/1 (+https://github.com/JoeyHammoth/project-umbra)' },
        });
        // Drain so the socket is released; the body is not needed.
        await response.arrayBuffer();
        if (response.status < 400) return null;
        if (attempt === 1) return `HTTP ${response.status}`;
      } catch (error) {
        if (attempt === 1) return error instanceof Error ? error.message : String(error);
      }
    }
    return 'unknown failure';
  }

  const broken = [];
  const queue = [...entries];
  const workers = Array.from({ length: Math.min(8, queue.length) }, async () => {
    while (queue.length > 0) {
      const [url, places] = queue.shift();
      const failure = await probe(url);
      if (failure) broken.push({ url, places, failure });
    }
  });
  await Promise.all(workers);
  for (const item of broken) {
    console.error(
      `${item.places.join(', ')}: ${item.failure} for ${item.url}`,
    );
  }
  console.log(`checked ${entries.length} external links: ${broken.length} failed`);
  return broken.length === 0;
}

const files = markdownFiles();
for (const file of files) {
  if (!existsSync(file) || !statSync(file).isFile()) {
    console.error(`not a Markdown file: ${path.relative(root, file)}`);
    process.exit(2);
  }
}
const ok = external ? await checkExternal(files) : checkRelative(files);
process.exit(ok ? 0 : 1);
