# 0004 — Check documentation links on pull requests, external links on a schedule

**Status:** accepted (2026-12-14)

## Context

The repository carries 48 Markdown files — the README, six documents under
`docs/`, three ADRs, calibration reports, the wiki sources under `docs/wiki/` and
the community files — and 84 relative links between them. Nothing checks those
links, so a renamed section or a moved file fails only when a reader follows it
(issue #103).

Two things make the check less obvious than it looks.

1. **The wiki sources are not ordinary Markdown.** GitHub rewrites `[FAQ](FAQ)` to
   the wiki page `FAQ`, which is the file `docs/wiki/FAQ.md`. A checker that only
   tests the literal path reports all 25 of those links as broken, which would
   either fail every pull request or teach the maintainers to ignore the gate.
2. **External links are other servers' behaviour.** A documentation host, a
   badge service or a reference can rate-limit or reject a bot at any time. A gate
   wired to the network fails for reasons the pull request did not cause.

Measured on `main` at the time of this record: 48 files, 84 relative links, 0
broken outside `docs/wiki/`, and 25 wiki links that resolve only after the
`X` → `X.md` rewrite.

## Decision

1. **Gate pull requests on relative links only.** The check reads the files in
   the checkout and resolves paths; it makes no network request, so it cannot
   fail because someone else's server is down.
2. **Resolve a bare page name inside `docs/wiki/` to `<name>.md`,** so the wiki
   links are checked as links rather than excused from the gate.
3. **Check external URLs on a weekly schedule, not on pull requests.** A
   scheduled run opens an issue or reports a run; it does not block a merge.
4. **Use a committed script, not a new action.** `tools/check-links.mjs` with no
   dependencies runs in the existing workflow. Pinning a third-party action and
   fetching it on every pull request buys nothing here, and this repository
   already prefers its own gates (`tools/check-licensing.sh`,
   `tools/check-assets.sh`).
5. **Start with paths, then add heading anchors.** A path check catches the
   common rot; an anchor check needs a Markdown parser and can land later without
   changing the gate's promise.

## Consequences

- A broken relative link fails a pull request, and the message names the file and
  the target.
- The wiki keeps working: `docs/wiki/` links are checked under the rewrite, and a
  page renamed there needs its links updated in the same change.
- Link rot in the outside world is found weekly rather than at merge time. That
  is a report, not a gate.
- The checker is a few dozen lines of Node with no dependencies, which is also
  why a contributor can own it without learning a new tool.

## Alternatives considered

- **`lycheeverse/lychee-action` on pull requests.** A capable checker, but it is
  another action to pin, it fetches a binary, and its external-link defaults are
  exactly what the gate must not do. Rejected for the merge gate; acceptable for
  the scheduled job if the committed script ever becomes a burden.
- **markdownlint only.** Checks structure, not whether a path exists. Rejected as
  the answer to #103, though it remains a sensible separate warning-level job.
- **No check.** The status quo: the repository's own rule ("a gate is not
  advisory") makes silent rot a defect.
