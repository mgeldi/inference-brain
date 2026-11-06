import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { describe, expect, it } from 'vitest';

// The inline script of index.html, run against a stand-in page: it is the one piece of the window
// that runs before the bundle, so it gets its own test next to the other build checks.

describe('theme_boot_script_sets_data_theme_before_first_paint', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  const script = /<script>([\s\S]*?)<\/script>/.exec(html)?.[1] ?? '';

  /** Runs the inline script of index.html with a stand-in page. */
  function boot(options: { hint?: string | null; light?: boolean; storageThrows?: boolean; matchMediaThrows?: boolean }): string | undefined {
    const set = new Map<string, string>();
    runInNewContext(script, {
      document: { documentElement: { setAttribute: (name: string, value: string) => set.set(name, value) } },
      window: {
        get localStorage() {
          if (options.storageThrows === true) throw new Error('blocked');
          return { getItem: () => options.hint ?? null };
        },
        matchMedia: () => {
          if (options.matchMediaThrows === true) throw new Error('no matchMedia');
          return { matches: options.light === true };
        },
      },
    });
    return set.get('data-theme');
  }

  it('runs before the bundle, so that the first paint has a theme', () => {
    expect(script).not.toBe('');
    expect(html.indexOf('<script>')).toBeLessThan(html.indexOf('<script type="module"'));
    expect(html.indexOf('<script>')).toBeLessThan(html.indexOf('<div id="root">'));
  });

  it('takes the system theme when no hint is left', () => {
    expect(boot({ light: true })).toBe('light');
    expect(boot({ light: false })).toBe('dark');
  });

  it('prefers the hint of the last explicit choice to the system', () => {
    expect(boot({ hint: 'dark', light: true })).toBe('dark');
    expect(boot({ hint: 'light', light: false })).toBe('light');
  });

  it('ignores a hint that is not a theme, and survives blocked storage and a missing media query', () => {
    expect(boot({ hint: 'purple', light: true })).toBe('light');
    expect(boot({ storageThrows: true, light: true })).toBe('light');
    expect(boot({ matchMediaThrows: true })).toBe('dark');
  });

  it('reads the key the window writes', () => {
    const preferences = readFileSync(new URL('../src/app/preferences.ts', import.meta.url), 'utf8');
    const key = /THEME_HINT_KEY = '([^']+)'/.exec(preferences)?.[1] ?? 'missing';

    expect(script).toContain(`'${key}'`);
  });
});
