import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './App';
import { applyTheme, initialTheme, readStoredTheme } from './theme';
import './styles.css';

// Before the first paint, so a reader who chose light does not get a flash of the
// dark canvas. The stored choice wins; otherwise the operating system decides.
applyTheme(
  initialTheme(
    readStoredTheme(window.localStorage),
    window.matchMedia('(prefers-color-scheme: light)').matches,
  ),
  document.documentElement,
);

const container = document.getElementById('root');
if (!container) {
  throw new Error('index.html is missing #root');
}

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

// Registered after the first paint, so the shell is cached for the second visit
// without competing with the load that is being measured. The script is in
// `public/`, so its URL follows the deployment's base path rather than assuming
// a root-relative one.
if ('serviceWorker' in navigator) {
  window.addEventListener('load', () => {
    void navigator.serviceWorker.register(new URL('sw.js', document.baseURI).href);
  });
}
