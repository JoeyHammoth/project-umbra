/**
 * The light/dark switch.
 *
 * A button, not a checkbox: it is one tap, it states what it will do, and it does
 * not pretend the page is an on/off setting. The document carries the theme before
 * this first renders (`main.tsx` applies it), so the button reads the attribute
 * rather than guessing what the page is showing.
 */

import { useEffect, useState } from 'react';

import { THEME, applyTheme, otherTheme, storeTheme, toggleLabel } from './theme';
import type { ThemeName } from './theme';

export function ThemeToggle() {
  const [theme, setTheme] = useState<ThemeName>(THEME.defaultTheme);

  useEffect(() => {
    const declared = document.documentElement.dataset.theme;
    setTheme(declared === 'light' ? 'light' : 'dark');
  }, []);

  const { text, label } = toggleLabel(theme);

  return (
    <button
      type="button"
      className="theme-toggle"
      data-testid="theme-toggle"
      aria-label={label}
      onClick={() => {
        const next = otherTheme(theme);
        applyTheme(next, document.documentElement);
        storeTheme(window.localStorage, next);
        setTheme(next);
      }}
    >
      <span aria-hidden="true">{text}</span>
    </button>
  );
}
