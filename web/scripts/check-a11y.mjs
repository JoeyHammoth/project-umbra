/**
 * Asserts that a Lighthouse accessibility report is a clean 100/100.
 *
 * The workflow runs `lighthouse@12 --only-categories=accessibility` against the
 * built `dist/` and hands the JSON report here. "No failing audits" means every
 * audit in the accessibility category is either scored 1 or unscored
 * (`score: null`, an informational audit rather than a failure) — a weight of
 * zero is not a reason to ignore a failed check.
 *
 * Usage: node scripts/check-a11y.mjs <lighthouse-report.json>
 */

import { readFileSync } from 'node:fs';

const file = process.argv[2];
if (!file) {
  console.error('usage: node scripts/check-a11y.mjs <lighthouse-report.json>');
  process.exit(2);
}

let report;
try {
  report = JSON.parse(readFileSync(file, 'utf8'));
} catch (error) {
  console.error(`cannot read Lighthouse report ${file}: ${error instanceof Error ? error.message : error}`);
  process.exit(2);
}

const category = report.categories?.accessibility;
if (!category) {
  console.error('the Lighthouse report has no accessibility category');
  process.exit(1);
}

const audits = report.audits ?? {};
const failing = [];
for (const ref of category.auditRefs ?? []) {
  const audit = audits[ref.id];
  if (!audit) continue;
  if (audit.score !== null && audit.score !== undefined && audit.score < 1) {
    failing.push({ id: ref.id, title: audit.title, score: audit.score, displayValue: audit.displayValue });
  }
}

const score = category.score;
if (score !== 1 || failing.length > 0) {
  const shown = score === null || score === undefined ? 'unscored' : `${Math.round(score * 100)}/100`;
  console.error(`accessibility ${shown}, ${failing.length} failing audit(s)`);
  for (const audit of failing) {
    const value = audit.displayValue ? ` — ${audit.displayValue}` : '';
    console.error(`  ${audit.id}: ${audit.title} (score ${audit.score})${value}`);
  }
  process.exit(1);
}

console.log(`accessibility 100/100: ${category.auditRefs.length} audits, none failing`);
