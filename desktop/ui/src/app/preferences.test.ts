import { describe, expect, it } from 'vitest';

import { DEFAULT_PREFS } from './store';
import {
  SIZE_ZOOM,
  THEME_HINT_KEY,
  applyPrefs,
  resolveTheme,
  zoomOf,
  type PreferenceTarget,
} from './preferences';
import { languageFor, pseudoRequested } from './language';

function target(options: { light?: boolean; storage?: Map<string, string> | null; shell?: boolean } = {}) {
  const attributes = new Map<string, string>();
  /** Every size the page was asked for: `null` is "the page scales nothing". */
  const sizes: (number | null)[] = [];
  const storage = options.storage === undefined ? new Map<string, string>() : options.storage;
  const stand: PreferenceTarget = {
    root: {
      setAttribute: (name, value) => {
        attributes.set(name, value);
      },
      removeAttribute: (name) => {
        attributes.delete(name);
      },
    },
    shellScalesSize: () => options.shell ?? false,
    setSize: (factor) => {
      sizes.push(factor);
    },
    prefersLight: () => options.light ?? false,
    storage:
      storage === null
        ? null
        : {
            setItem: (key, value) => {
              storage.set(key, value);
            },
            removeItem: (key) => {
              storage.delete(key);
            },
          },
  };
  return { attributes, storage, sizes, stand };
}

describe('preferences become attributes of <html>', () => {
  it('resolves "system" to the system theme and an explicit theme to itself', () => {
    expect(resolveTheme('system', true)).toBe('light');
    expect(resolveTheme('system', false)).toBe('dark');
    expect(resolveTheme('dark', true)).toBe('dark');
    expect(resolveTheme('light', false)).toBe('light');
  });

  it('writes the theme, the contrast, the motion and the language', () => {
    const { attributes, stand } = target({ light: true });

    applyPrefs({ ...DEFAULT_PREFS, theme: 'system', contrast: 'high', reduced_motion: true }, 'de', stand);

    expect(Object.fromEntries(attributes)).toEqual({
      'data-theme': 'light',
      'data-contrast': 'more',
      'data-motion': 'reduce',
      'data-size': 'standard',
      lang: 'de',
    });
  });

  it('takes the contrast and motion attributes away again, and calls the pseudo-locale English', () => {
    const { attributes, stand } = target();
    applyPrefs({ ...DEFAULT_PREFS, contrast: 'high', reduced_motion: true }, 'de', stand);

    applyPrefs({ ...DEFAULT_PREFS, theme: 'dark' }, 'xx', stand);

    expect(Object.fromEntries(attributes)).toEqual({ 'data-theme': 'dark', 'data-size': 'standard', lang: 'en' });
  });

  it('sizes the page: the shell zooms the window, a page without one scales its own root', () => {
    const inShell = target({ shell: true });
    applyPrefs({ ...DEFAULT_PREFS, ui_size: 'large' }, 'en', inShell.stand);
    expect(inShell.attributes.get('data-size')).toBe('large');
    expect(inShell.sizes).toEqual([null]);

    const inABrowser = target();
    applyPrefs({ ...DEFAULT_PREFS, ui_size: 'large' }, 'en', inABrowser.stand);
    expect(inABrowser.attributes.get('data-size')).toBe('large');
    expect(inABrowser.sizes).toEqual([1.25]);
  });

  it('leaves the page at the size it came with when the size is the standard one', () => {
    const { sizes, stand } = target();

    applyPrefs({ ...DEFAULT_PREFS, ui_size: 'compact' }, 'en', stand);
    applyPrefs({ ...DEFAULT_PREFS, ui_size: 'standard' }, 'en', stand);

    expect(sizes).toEqual([0.9, null]);
  });

  it('the three sizes are the factors of the design, and standard is 100 %', () => {
    expect(SIZE_ZOOM).toEqual({ compact: 0.9, standard: 1, large: 1.25 });
    expect(zoomOf({ ...DEFAULT_PREFS, ui_size: 'compact' })).toBe(0.9);
    expect(zoomOf({ ...DEFAULT_PREFS, ui_size: 'large' })).toBe(1.25);
    expect(zoomOf(DEFAULT_PREFS)).toBe(1);
  });

  it('leaves a hint of an explicit theme for the next first paint, and none for "system"', () => {
    const { storage, stand } = target();

    applyPrefs({ ...DEFAULT_PREFS, theme: 'light' }, 'en', stand);
    expect(storage?.get(THEME_HINT_KEY)).toBe('light');

    applyPrefs({ ...DEFAULT_PREFS, theme: 'system' }, 'en', stand);
    expect(storage?.has(THEME_HINT_KEY)).toBe(false);
  });

  it('works without storage and when storage throws', () => {
    const none = target({ storage: null });
    const throwing: PreferenceTarget = {
      ...target().stand,
      storage: {
        setItem: () => {
          throw new Error('blocked');
        },
        removeItem: () => {
          throw new Error('blocked');
        },
      },
    };

    expect(() => {
      applyPrefs(DEFAULT_PREFS, 'en', none.stand);
    }).not.toThrow();
    expect(() => {
      applyPrefs({ ...DEFAULT_PREFS, theme: 'dark' }, 'en', throwing);
    }).not.toThrow();
  });
});

describe('the language of the window', () => {
  it('follows the preference, then the system, and the address only where a build allows the pseudo-locale', () => {
    expect(languageFor('de', ['en'], false)).toBe('de');
    expect(languageFor('auto', ['de-DE'], false)).toBe('de');
    expect(languageFor('en', ['de'], true)).toBe('xx');
    expect(pseudoRequested('?lang=xx&scenario=ready', true)).toBe(true);
    expect(pseudoRequested('?lang=xx', false)).toBe(false);
    expect(pseudoRequested('?lang=de', true)).toBe(false);
    expect(pseudoRequested('', true)).toBe(false);
  });
});
