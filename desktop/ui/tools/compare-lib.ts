// The naming and the page of `pnpm compare`: which mockup shot goes with which build shot, and the
// HTML that puts them side by side. Pure, so that a test pins it; compare.ts does the file work.
import { existsSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

/** The scenario whose mockup shot has no scenario in its file name (`home-dark.png`). */
export const DEFAULT_SCENARIO = 'ready';

export interface CompareArgs {
  readonly screen: string;
  readonly scenario: string;
  readonly theme: 'dark' | 'light';
  readonly lang: string;
  /** A run directory of target/desktop-shots, or null for the newest one that holds the build shot. */
  readonly run: string | null;
  /** The mockup shot's file stem when it is not <screen>[-<scenario>]-<theme>. */
  readonly mockup: string | null;
}

export const USAGE =
  'usage: pnpm compare <screen> <scenario> <theme> [--lang en] [--run <dir>] [--mockup <file stem>]';

/** The arguments of the command line, or the message that says what is wrong. */
export function parseArgs(argv: readonly string[]): CompareArgs | string {
  const positional: string[] = [];
  const named = new Map<string, string>();
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index] ?? '';
    if (argument.startsWith('--')) {
      const value = argv[index + 1];
      if (value === undefined || value.startsWith('--')) return `${argument} needs a value. ${USAGE}`;
      named.set(argument.slice(2), value);
      index += 1;
    } else {
      positional.push(argument);
    }
  }
  const [screen, scenario, theme, ...extra] = positional;
  if (screen === undefined || scenario === undefined || theme === undefined || extra.length > 0) return USAGE;
  if (theme !== 'dark' && theme !== 'light') return `the theme is dark or light, not ${theme}. ${USAGE}`;
  for (const key of named.keys()) {
    if (!['lang', 'run', 'mockup'].includes(key)) return `unknown option --${key}. ${USAGE}`;
  }
  return {
    screen,
    scenario,
    theme,
    lang: named.get('lang') ?? 'en',
    run: named.get('run') ?? null,
    mockup: named.get('mockup') ?? null,
  };
}

/** The mockup shot: `home-dark.png` for the default scenario, `home-lease-dark.png` for another. */
export function mockupFile(args: CompareArgs): string {
  if (args.mockup !== null) return `${args.mockup}.png`;
  const middle = args.scenario === DEFAULT_SCENARIO ? '' : `-${args.scenario}`;
  return `${args.screen}${middle}-${args.theme}.png`;
}

/** The build shot a Playwright spec writes: <screen>-<scenario>-<theme>-<lang>.png. */
export function buildFile(args: CompareArgs): string {
  return `${args.screen}-${args.scenario}-${args.theme}-${args.lang}.png`;
}

/** The side-by-side image: target/desktop-shots/compare/<screen>-<scenario>-<theme>.png. */
export function outputFile(args: CompareArgs): string {
  return `${args.screen}-${args.scenario}-${args.theme}.png`;
}

/**
 * The run directory of `root` that holds `file`, the most recently written one first. `null` when
 * no run has it.
 */
export function newestRunWith(root: string, file: string): string | null {
  if (!existsSync(root)) return null;
  const runs = readdirSync(root, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && entry.name !== 'compare' && existsSync(join(root, entry.name, file)))
    .map((entry) => ({ name: entry.name, time: statSync(join(root, entry.name, file)).mtimeMs }))
    .sort((a, b) => b.time - a.time);
  return runs[0]?.name ?? null;
}

/** The page that shows the mockup on the left and the build on the right, each at its own size. */
export function pageHtml(mockup: string, build: string): string {
  const figure = (caption: string, source: string): string =>
    `<figure><figcaption>${caption}</figcaption><img alt="${caption}" src="${source}"></figure>`;
  return (
    '<!doctype html><meta charset="utf-8"><style>' +
    'body{margin:0;background:#444;display:flex;gap:16px;align-items:flex-start;font:12px sans-serif;color:#eee}' +
    'figure{margin:0}figcaption{padding:4px 8px}img{display:block}' +
    `</style>${figure('mockup', mockup)}${figure('build', build)}`
  );
}
