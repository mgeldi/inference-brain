import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

import { contrastRatio } from '../src/lib/contrast.ts';

// tokens_meet_contrast: the contrast the design system promises, computed from tokens.css itself.
// DESIGN.md "Accessibility": text >= 4.5:1 on every surface it can sit on, in both themes; glyphs,
// the focus ring and chart marks >= 3:1; field boundaries >= 3:1 under increased contrast.

const css = readFileSync(new URL('../src/styles/tokens.css', import.meta.url), 'utf8');

/** The `--ib-*` declarations of the first block that opens with `selector`. */
function block(selector: string): Map<string, string> {
  const start = css.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`tokens.css has no block ${selector}`);
  const end = css.indexOf('\n}', start);
  const body = css.slice(start, end);
  return new Map([...body.matchAll(/(--ib-[\w-]+):\s*([^;]+);/g)].map((match) => [match[1] ?? '', (match[2] ?? '').trim()]));
}

type Theme = ReadonlyMap<string, string>;

function theme(...selectors: string[]): Theme {
  const merged = new Map<string, string>();
  for (const selector of selectors) for (const [name, value] of block(selector)) merged.set(name, value);
  return merged;
}

const DARK = theme(':root');
const LIGHT = theme(':root[data-theme="light"]');
const DARK_MORE = theme(':root', ':root[data-contrast="more"]');
const LIGHT_MORE = theme(':root[data-theme="light"]', ':root[data-theme="light"][data-contrast="more"]');

function ratio(themeMap: Theme, foreground: string, background: string): number {
  const found = contrastRatio(themeMap.get(foreground) ?? '', themeMap.get(background) ?? '');
  if (found === null) throw new Error(`${foreground} on ${background}: not solid colours`);
  return found;
}

const SURFACES = ['--ib-ground', '--ib-panel', '--ib-surface', '--ib-surface-2', '--ib-field'] as const;
const THEMES = [
  ['dark', DARK],
  ['light', LIGHT],
  ['dark, increased contrast', DARK_MORE],
  ['light, increased contrast', LIGHT_MORE],
] as const;

describe('tokens_meet_contrast', () => {
  it('reads the same list of tokens in the dark and the light block', () => {
    expect([...LIGHT.keys()].filter((name) => !DARK.has(name))).toEqual([]);
    expect(LIGHT.size).toBeGreaterThan(40);
  });

  for (const [name, themeMap] of THEMES) {
    it(`gives every text tier at least 4.5:1 on every surface (${name})`, () => {
      const failures: string[] = [];
      for (const text of ['--ib-fg', '--ib-fg-2', '--ib-fg-3']) {
        for (const surface of SURFACES) {
          const found = ratio(themeMap, text, surface);
          if (found < 4.5) failures.push(`${text} on ${surface}: ${found.toFixed(2)}`);
        }
      }
      expect(failures).toEqual([]);
    });
  }

  for (const theme of ['dark', 'light'] as const) {
    const themeMap = theme === 'dark' ? DARK : LIGHT;
    it(`gives status and iris text at least 4.5:1 on every surface (${theme})`, () => {
      const failures: string[] = [];
      for (const text of ['--ib-iris', '--ib-good-fg', '--ib-warn-fg', '--ib-bad-fg']) {
        for (const surface of SURFACES) {
          const found = ratio(themeMap, text, surface);
          if (found < 4.5) failures.push(`${text} on ${surface}: ${found.toFixed(2)}`);
        }
      }
      // The light iris is the one that sits closest to the line (4.52:1 on the ground).
      expect(failures).toEqual([]);
    });

    it(`gives glyphs, the focus ring and the chart marks at least 3:1 on the panel, surface and surface-2 (${theme})`, () => {
      const failures: string[] = [];
      const marks = ['--ib-iris', '--ib-good', '--ib-warn', '--ib-bad', '--ib-series-1', '--ib-series-2', '--ib-series-3', '--ib-series-4', '--ib-series-5'];
      for (const mark of marks) {
        for (const surface of ['--ib-panel', '--ib-surface', '--ib-surface-2']) {
          const found = ratio(themeMap, mark, surface);
          if (found < 3) failures.push(`${mark} on ${surface}: ${found.toFixed(2)}`);
        }
      }
      expect(failures).toEqual([]);
    });
  }

  for (const [name, themeMap] of [
    ['dark', DARK_MORE],
    ['light', LIGHT_MORE],
  ] as const) {
    it(`raises the field boundary to 3:1 against its fill under increased contrast (${name})`, () => {
      expect(ratio(themeMap, '--ib-line-field', '--ib-field')).toBeGreaterThanOrEqual(3);
      expect(ratio(themeMap, '--ib-line-field', '--ib-panel')).toBeGreaterThanOrEqual(3);
    });
  }

  it('keeps the copy confirmation in step with the token', () => {
    expect(DARK.get('--ib-hold-copied')).toBe('1400ms');
    expect(DARK.get('--ib-hold-toast')).toBe('5000ms');
  });
});
