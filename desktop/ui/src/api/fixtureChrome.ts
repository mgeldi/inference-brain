// What the fixture build adds to the page around the app: the mark that says the numbers are sample
// data, the options as attributes (so a spec or a stylesheet can read them), and the dev-only
// scenario switcher. Fixture-only: nothing here is in the production bundle.
import {
  FIXTURE_SENTINEL,
  LANGS,
  MODES,
  SCENARIO_NAMES,
  THEMES,
  VIEWS,
  fixtureQuery,
  type FixtureOptions,
} from './fixtureOptions';

/** The part of `document` the marker touches, so a test can pass a stand-in. */
export interface PageLike {
  title: string;
  readonly documentElement: { setAttribute(name: string, value: string): void };
}

/** The attributes of `<html>` in the fixture build. */
export function sampleDataAttributes(options: FixtureOptions): Record<string, string> {
  return {
    'data-fixture-api': FIXTURE_SENTINEL,
    'data-sample-data': 'true',
    'data-scenario': options.scenario,
    'data-locale': options.lang,
    'data-mode': options.mode,
    'data-view': options.view,
    // The pseudo-locale is English text made longer; `xx` is not a language code a reader accepts.
    lang: options.lang === 'de' ? 'de' : 'en',
    ...(options.theme === null ? {} : { 'data-theme': options.theme }),
  };
}

/** Marks the page as sample data: the title says so, and `<html>` carries the options. */
export function installFixtureChrome(page: PageLike, options: FixtureOptions): void {
  for (const [name, value] of Object.entries(sampleDataAttributes(options))) {
    page.documentElement.setAttribute(name, value);
  }
  page.title = `${page.title} (sample data)`;
}

function select(doc: Document, label: string, values: readonly string[], current: string): HTMLSelectElement {
  const element = doc.createElement('select');
  element.setAttribute('aria-label', label);
  element.dataset.option = label;
  for (const value of values) {
    const option = doc.createElement('option');
    option.value = value;
    option.textContent = value;
    option.selected = value === current;
    element.append(option);
  }
  return element;
}

/**
 * The dev-only "Mockup" switcher (`?switcher=1`): one select per option, a reload on change. It is
 * plain DOM so that the app's own components stay free of fixture text.
 */
export function mountSwitcher(doc: Document, options: FixtureOptions, go: (query: string) => void): void {
  const panel = doc.createElement('div');
  panel.setAttribute('role', 'group');
  panel.setAttribute('aria-label', 'Mockup');
  panel.dataset.fixtureSwitcher = 'true';
  panel.style.cssText =
    'position:fixed;right:8px;bottom:8px;z-index:2147483647;display:flex;gap:4px;padding:4px;' +
    'background:#111;color:#eee;font:12px sans-serif;border-radius:6px';
  const controls: [string, readonly string[], string][] = [
    ['scenario', SCENARIO_NAMES, options.scenario],
    ['theme', THEMES, options.theme ?? 'dark'],
    ['lang', LANGS, options.lang],
    ['mode', MODES, options.mode],
    ['view', VIEWS, options.view],
  ];
  const elements = controls.map(([label, values, current]) => select(doc, label, values, current));
  const read = (label: string): string => elements.find((e) => e.dataset.option === label)?.value ?? '';
  for (const element of elements) {
    element.addEventListener('change', () => {
      go(fixtureQuery(optionsFrom(read, options)));
    });
  }
  panel.append(...elements);
  doc.body.append(panel);
}

/** The options the selects now show; a value that is not one of the words keeps the old option. */
function optionsFrom(read: (label: string) => string, old: FixtureOptions): FixtureOptions {
  const only = <const T extends readonly string[]>(allowed: T, value: string): T[number] | null =>
    allowed.find((candidate) => candidate === value) ?? null;
  return {
    ...old,
    scenario: only(SCENARIO_NAMES, read('scenario')) ?? old.scenario,
    theme: only(THEMES, read('theme')) ?? old.theme,
    lang: only(LANGS, read('lang')) ?? old.lang,
    mode: only(MODES, read('mode')) ?? old.mode,
    view: only(VIEWS, read('view')) ?? old.view,
  };
}
