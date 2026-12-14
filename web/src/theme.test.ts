import assert from 'node:assert/strict';
import test from 'node:test';

import { THEME, initialTheme, otherTheme, parseTheme, readStoredTheme, storeTheme, toggleLabel } from './theme.ts';

test('the manifest names the preset the stylesheet implements', () => {
  assert.equal(THEME.preset, 'aurora');
  assert.equal(THEME.defaultTheme, 'dark');
  // The tokens file keys its light palette off this attribute, so it has to be
  // one of the two themes the switch can produce.
  assert.ok(['dark', 'light'].includes(THEME.defaultTheme));
});

test('only the two themes parse', () => {
  assert.equal(parseTheme('dark'), 'dark');
  assert.equal(parseTheme('light'), 'light');
  assert.equal(parseTheme('LIGHT'), null);
  assert.equal(parseTheme(null), null);
  assert.equal(parseTheme(''), null);
});

test('the other theme is always the other one', () => {
  assert.equal(otherTheme('dark'), 'light');
  assert.equal(otherTheme('light'), 'dark');
});

test('a stored choice wins over the operating system', () => {
  assert.equal(initialTheme('light', false), 'light');
  assert.equal(initialTheme('dark', true), 'dark');
});

test('without a stored choice the system decides, and dark is the default', () => {
  assert.equal(initialTheme(null, true), 'light');
  assert.equal(initialTheme(null, false), 'dark');
  // A value nobody wrote is not a choice.
  assert.equal(initialTheme('sepia', true), 'light');
});

test('storage that throws does not break the switch', () => {
  const throwing = {
    getItem() {
      throw new Error('denied');
    },
    setItem() {
      throw new Error('denied');
    },
  };
  assert.equal(readStoredTheme(throwing), null);
  assert.doesNotThrow(() => storeTheme(throwing, 'light'));
  assert.equal(readStoredTheme(null), null);
});

test('storage round-trips the choice', () => {
  const map = new Map<string, string>();
  storeTheme({ setItem: (key, value) => void map.set(key, value) }, 'light');
  assert.equal(readStoredTheme({ getItem: (key) => map.get(key) ?? null }), 'light');
});

test('the button names the theme it switches to', () => {
  assert.equal(toggleLabel('dark').text, 'Light');
  assert.equal(toggleLabel('light').text, 'Dark');
  assert.match(toggleLabel('dark').label, /Switch to light/);
});
