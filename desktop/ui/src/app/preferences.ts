// Preferences on the page: what the saved `ui.toml` says becomes attributes of `<html>` (theme,
// contrast, motion, language), which the design tokens and the screen readers read. The first
// paint is not waiting for this: `index.html` sets the theme before the bundle loads, from a hint
// the last run left (or the system), and this file makes it exact once the shell has answered.
import { useSyncExternalStore } from 'react';

import type { UiPrefs } from '../api';
import type { Language } from '../i18n';

/** The key of the one hint kept in the page's storage: the last explicit theme, to avoid a flash. */
export const THEME_HINT_KEY = 'ib-theme-hint';

/** What `applyPrefs` touches; the page passes its own, a test passes stand-ins. */
export interface PreferenceTarget {
  readonly root: {
    setAttribute(name: string, value: string): void;
    removeAttribute(name: string): void;
  };
  /** Whether the window's own shell scales the page: the desktop shell zooms its webview, a page
   *  in a browser (the fixture build, `vite dev`) has nobody to ask. */
  shellScalesSize(): boolean;
  /** Scales the page's root by `factor`, or removes the page's own scale for `null`. What stands
   *  in for the shell's webview zoom where there is no shell — see [`SIZE_ZOOM`]. */
  setSize(factor: number | null): void;
  /** Whether the system asks for a light theme. */
  prefersLight(): boolean;
  /** The page's storage for the theme hint, or `null` where there is none or it throws. */
  readonly storage: { setItem(key: string, value: string): void; removeItem(key: string): void } | null;
}

/**
 * The factor of each size: the same three numbers the shell gives its webview
 * (`UiSize::zoom` of `src/desktop/prefs.rs`). The size is the window's zoom and never a font size,
 * so text, spacing and controls grow together and the 4-px grid stays a grid.
 */
export const SIZE_ZOOM: Readonly<Record<UiPrefs['ui_size'], number>> = {
  compact: 0.9,
  standard: 1,
  large: 1.25,
};

/** The factor the window of `prefs` draws at. */
export function zoomOf(prefs: UiPrefs): number {
  return SIZE_ZOOM[prefs.ui_size];
}

/** The theme a preference comes to: an explicit choice, or the system's. */
export function resolveTheme(theme: UiPrefs['theme'], prefersLight: boolean): 'dark' | 'light' {
  if (theme === 'system') return prefersLight ? 'light' : 'dark';
  return theme;
}

function remember(storage: PreferenceTarget['storage'], theme: UiPrefs['theme']): void {
  if (storage === null) return;
  try {
    if (theme === 'system') storage.removeItem(THEME_HINT_KEY);
    else storage.setItem(THEME_HINT_KEY, theme);
  } catch {
    // A private window or blocked storage: the hint is a convenience, the file is the truth.
  }
}

/** Writes `prefs` onto the page: `data-theme`, `data-contrast`, `data-motion`, `data-size` and `lang`. */
export function applyPrefs(prefs: UiPrefs, language: Language, target: PreferenceTarget): void {
  const { root } = target;
  root.setAttribute('data-theme', resolveTheme(prefs.theme, target.prefersLight()));
  if (prefs.contrast === 'high') root.setAttribute('data-contrast', 'more');
  else root.removeAttribute('data-contrast');
  if (prefs.reduced_motion) root.setAttribute('data-motion', 'reduce');
  else root.removeAttribute('data-motion');
  // The size is the window's own zoom. Where a shell zooms the webview, the page scales nothing:
  // the two together would be a third size nobody chose. Where there is no shell, the root carries
  // the factor, which is what a screenshot of the fixture build shows.
  root.setAttribute('data-size', prefs.ui_size);
  const factor = zoomOf(prefs);
  if (target.shellScalesSize() || factor === 1) target.setSize(null);
  else target.setSize(factor);
  // The pseudo-locale is English made longer; `xx` is not a language code a reader accepts.
  root.setAttribute('lang', language === 'de' ? 'de' : 'en');
  remember(target.storage, prefs.theme);
}

function storageOrNull(): PreferenceTarget['storage'] {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/**
 * Whether the page runs inside the desktop shell: Tauri's own object stands on the window of a
 * shell, and in no browser. The shell is what zooms the webview (`ui.toml`'s `ui_size`).
 */
export function inShell(): boolean {
  return '__TAURI_INTERNALS__' in window;
}

/** The page's own target: `<html>`, the system's colour scheme query, `localStorage`. */
export function pageTarget(): PreferenceTarget {
  return {
    root: document.documentElement,
    shellScalesSize: inShell,
    setSize: (factor) => {
      if (factor === null) document.documentElement.style.removeProperty('zoom');
      else document.documentElement.style.zoom = String(factor);
    },
    prefersLight: () => window.matchMedia('(prefers-color-scheme: light)').matches,
    storage: storageOrNull(),
  };
}

/**
 * Calls `onChange` when the system's colour scheme changes (the person flips the desktop's theme
 * while the preference says "match system"). Returns the function that stops listening.
 */
export function watchSystemTheme(onChange: () => void): () => void {
  const query = window.matchMedia('(prefers-color-scheme: light)');
  query.addEventListener('change', onChange);
  return () => {
    query.removeEventListener('change', onChange);
  };
}

function subscribeToTheme(notify: () => void): () => void {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  return () => {
    observer.disconnect();
  };
}

/** The theme the page is showing now (`<html data-theme>`), whichever way it was chosen. */
export function useDocumentTheme(): 'dark' | 'light' {
  return useSyncExternalStore(
    subscribeToTheme,
    () => (document.documentElement.getAttribute('data-theme') === 'light' ? 'light' : 'dark'),
    () => 'dark',
  );
}
