/**
 * The site's theme manifest and the light/dark switch.
 *
 * One file declares the character the foundation's style guide asks for — preset,
 * hue, fonts, motion, stage — and the rest of the app reads it from here or from
 * the tokens that mirror it. `web/src/tokens.css` is the CSS half of this file;
 * when a colour or duration changes, both change together.
 *
 * The switch is deliberately small and testable: everything that decides what the
 * page should look like is a pure function, and only `applyTheme` touches the DOM.
 */

export type ThemeName = 'dark' | 'light';

/**
 * The character this project declares.
 *
 * `aurora` is the preset for developer tools and instruments: dark by default,
 * elevation through lightness rather than shadow, glow on the hero and the hovered
 * card only. The hue is the project's own amber (the light this instrument is read
 * under) with a cool blue second accent for measurement values.
 *
 * `stage.concept` is the rain view, which is real geometry from a real sample;
 * the hero's own figure (`MuonFigure`) is a schematic of the same scene, drawn so
 * the flux, the rock and the void are legible before any stage has run.
 */
export const THEME = {
  preset: 'aurora',
  archetype: 'luminous',
  mood: ['precise', 'calm', 'candid'],
  accentHue: 85,
  accent2Hue: 215,
  defaultTheme: 'dark',
  motifs: ['soft-glow', 'grain', 'grid-lines'],
  motion: { intensity: 'minimal', smoothScroll: false, pageTransitions: false },
  stage: { kind: 'diagram3d', concept: 'The rain view: real muon tracks through the scene, one draw call.' },
  links: {
    site: 'https://joeyhammoth.github.io/project-umbra/',
    repo: 'https://github.com/JoeyHammoth/project-umbra',
    docs: 'https://github.com/JoeyHammoth/project-umbra/tree/main/docs',
    wiki: 'https://github.com/JoeyHammoth/project-umbra/wiki',
  },
} as const;

/** The other theme. */
export function otherTheme(theme: ThemeName): ThemeName {
  return theme === 'dark' ? 'light' : 'dark';
}

/** A stored or declared value, or `null` when it is not one of the two themes. */
export function parseTheme(value: string | null | undefined): ThemeName | null {
  return value === 'dark' || value === 'light' ? value : null;
}

/**
 * The theme a first visit starts in.
 *
 * A stored choice wins, because it is what the reader last asked for. Otherwise
 * the operating system's preference decides, and `dark` is the fallback: it is
 * this project's own default and the canvas ramps are drawn for it.
 */
export function initialTheme(stored: string | null | undefined, prefersLight: boolean): ThemeName {
  return parseTheme(stored) ?? (prefersLight ? 'light' : 'dark');
}

/** Reads the stored choice, tolerating storage that throws (private modes, quotas). */
export function readStoredTheme(storage: { getItem(key: string): string | null } | null): string | null {
  if (!storage) return null;
  try {
    return storage.getItem('umbra-theme');
  } catch {
    return null;
  }
}

/** Persists the choice, tolerating the same failures. */
export function storeTheme(
  storage: { setItem(key: string, value: string): void } | null,
  theme: ThemeName,
): void {
  if (!storage) return;
  try {
    storage.setItem('umbra-theme', theme);
  } catch {
    // A browser that refuses storage still gets the switch for this visit.
  }
}

/** Applies a theme to the document: `data-theme` drives the tokens. */
export function applyTheme(theme: ThemeName, root: HTMLElement): void {
  root.dataset.theme = theme;
  root.dataset.preset = THEME.preset;
}

/** The label a screen reader hears, and the visible word on the button. */
export function toggleLabel(theme: ThemeName): { text: string; label: string } {
  const next = otherTheme(theme);
  return { text: next === 'light' ? 'Light' : 'Dark', label: `Colour theme: ${theme}. Switch to ${next}.` };
}
