/**
 * The shareable URL: same URL, same universe.
 *
 * Spec §1.5 makes this a success criterion rather than a nicety. The whole page
 * state that matters is two things — the scene document, which carries the
 * geometry, the detectors and their poses, and the exposure — because every
 * downstream number is a deterministic function of those and the seed. So the
 * URL carries exactly those, and nothing derived: a link that also shipped the
 * counts would let a stale array disagree with the scene it claims to describe.
 *
 * The encoding is the scene document verbatim, base64url in the fragment. Not
 * compression, not a re-serialisation: `SceneSpec`'s loader rejects unknown keys
 * and checks units, so a URL that round-trips the text reproduces the operator
 * byte-for-byte, and a second encoder in TypeScript would be a second thing that
 * can disagree with the Rust loader. The fragment rather than the query keeps
 * the document out of server logs and out of the HTTP request entirely.
 */

/** Version prefix. A URL from a future encoder is rejected rather than guessed. */
const PREFIX = '#s=';

/** The page state a link reproduces. */
export interface SharedState {
  /** The §8.1 scene document, exactly as the loader will read it. */
  scene: string;
  /** Exposure in seconds. */
  exposure: number;
}

/** Base64url, which survives being pasted into a chat window. */
function toBase64Url(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

/** The inverse, padding restored because `atob` insists on it. */
function fromBase64Url(text: string): string {
  const padded = text.replace(/-/g, '+').replace(/_/g, '/');
  const remainder = padded.length % 4;
  const binary = atob(remainder === 0 ? padded : padded + '='.repeat(4 - remainder));
  const bytes = Uint8Array.from(binary, (character) => character.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

/** Whether a value is a plain object, without asserting its fields. */
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** Encodes the state as a fragment, including the leading `#`. */
export function encodeShare(state: SharedState): string {
  return `${PREFIX}${toBase64Url(
    JSON.stringify({ v: 1, scene: state.scene, exposure: state.exposure }),
  )}`;
}

/**
 * Reads a fragment back, or `null` if it is not one of ours.
 *
 * Every rejection is silent: a link with a typo in it should open the default
 * scene rather than a page that says the URL is invalid. What is *not* silent is
 * a scene the loader would reject — that still fails loudly, one step later,
 * where the error can say which key or unit is wrong.
 */
export function decodeShare(hash: string): SharedState | null {
  if (!hash.startsWith(PREFIX)) return null;
  try {
    const parsed = JSON.parse(fromBase64Url(hash.slice(PREFIX.length))) as unknown;
    if (!isRecord(parsed) || parsed.v !== 1) return null;
    const { scene, exposure } = parsed;
    if (typeof scene !== 'string' || typeof exposure !== 'number') return null;
    // A negative or non-finite exposure would be clamped into a different
    // universe than the link claims, which is worse than opening the default.
    if (!Number.isFinite(exposure) || exposure < 0) return null;
    // The document has to look like one; the strict checks belong to the Rust
    // loader, but a bare string here is not a scene and should not reach it.
    const document = JSON.parse(scene) as unknown;
    if (!isRecord(document) || typeof document.schema !== 'string') return null;
    return { scene, exposure };
  } catch {
    return null;
  }
}
