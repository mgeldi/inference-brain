// The options of the fixture build, read from the page's query string:
//   ?scenario=ready&theme=dark&lang=en&mode=simple&view=cards[&platform=windows][&facts=off|nofeed][&login=hyprland|hyprland_lua|sway|niri|other][&switcher=1]
// Fixture-only: nothing here is in the production bundle.

/** Written into the page (`data-fixture-api`) by the fixture build. The dist audit fails a
 *  production build that contains this string, which is how a fixture module that leaks in shows. */
export const FIXTURE_SENTINEL = 'ib-fixture-api-sentinel';

/** How long a model switch stays in `loading` before it is `ready`. */
export const SWITCH_MS = 2000;

/** The files of `scenarios/`, one per state of the window. The Rust test names the same fifteen.
 *  `strata` and `resident` (UI7) are the two placements the memory card draws: a launch spread over
 *  card, system memory and disk, and one that stands whole on the card. `archived` (AR2) is the model
 *  card archive: archived cards, two cards of one file, and cards whose file is missing. `borrower`
 *  (LB1) is a lease whose holder is a coordinator: its children hold the card, and no model of the
 *  daemon's own is loaded. */
export const SCENARIO_NAMES = [
  'ready',
  'loading',
  'restoring',
  'sleeping',
  'lease',
  'borrower',
  'failed',
  'notel',
  'empty',
  'daemon-gone',
  'stopped-by-user',
  'many-models',
  'strata',
  'windows',
  'resident',
  'archived',
] as const;
export const THEMES = ['dark', 'light'] as const;
/** `xx` is the pseudo-locale (longer, accented text) that the overflow checks run in. */
export const LANGS = ['en', 'de', 'xx'] as const;
export const MODES = ['simple', 'expert'] as const;
export const VIEWS = ['cards', 'list'] as const;
/** The system the product service reports (`ProductPlatform`): what an engine can be set up with differs. */
export const PLATFORMS = ['linux', 'windows'] as const;
/**
 * Whether the fixture product has the engine facts to give (`engines.ts`): `off` is a shell that has none,
 * `nofeed` one that has them but no source of newer versions, which is the real product's state today;
 * `cpubuild` the facts with a llama.cpp build the product installed that runs on the processor of a PC with a card;
 * `configured` a PC whose catalog defines its engines itself (blocks of the configuration, nothing installed or
 * adopted through the product), with the facts of such builds; `unreadable` the same PC whose catalog does not load
 * as the daemon loads it (the facts say why, and the window says it in plain words).
 */
export const FACTS = ['on', 'off', 'nofeed', 'cpubuild', 'configured', 'unreadable'] as const;

/**
 * What the session does with the "Start at login" entry: `entries` runs it, as a desktop environment does;
 * the others are compositors without a session manager, which run none, so the product names the line to add
 * to that compositor's own startup list (`autostart_manual`).
 */
export const LOGINS = ['entries', 'hyprland', 'hyprland_lua', 'sway', 'niri', 'other'] as const;

/**
 * The size of the window (`ui.toml`'s `ui_size`): `compact` is 90 %, `standard` 100 % — what every
 * window shows — and `large` 125 %. In the desktop shell the Rust side zooms the webview; the
 * fixture build scales its own root by the same factor, which is what a screenshot of the fixture
 * shows (`app/preferences.ts`).
 */
export const SIZES = ['compact', 'standard', 'large'] as const;
export type Size = (typeof SIZES)[number];

export type ScenarioName = (typeof SCENARIO_NAMES)[number];
export type Theme = (typeof THEMES)[number];
export type Lang = (typeof LANGS)[number];
export type Mode = (typeof MODES)[number];
export type View = (typeof VIEWS)[number];
export type Platform = (typeof PLATFORMS)[number];
export type Facts = (typeof FACTS)[number];
export type Login = (typeof LOGINS)[number];

export interface FixtureOptions {
  readonly scenario: ScenarioName;
  /** `null` leaves the theme to the page (the OS preference). */
  readonly theme: Theme | null;
  readonly lang: Lang;
  readonly mode: Mode;
  readonly view: View;
  readonly platform: Platform;
  readonly facts: Facts;
  /** What the session does with the "Start at login" entry. */
  readonly login: Login;
  /** The size of the window, as `ui.toml` keeps it. */
  readonly size: Size;
  /** Show the dev-only scenario switcher. */
  readonly switcher: boolean;
}

function pick<const T extends readonly string[]>(allowed: T, value: string | null): T[number] | null {
  return allowed.find((candidate) => candidate === value) ?? null;
}

/** The options a query string asks for; a missing or unknown value is the default. */
export function parseFixtureOptions(search: string): FixtureOptions {
  const query = new URLSearchParams(search);
  const scenario = pick(SCENARIO_NAMES, query.get('scenario')) ?? 'ready';
  return {
    scenario,
    theme: pick(THEMES, query.get('theme')),
    lang: pick(LANGS, query.get('lang')) ?? 'en',
    mode: pick(MODES, query.get('mode')) ?? 'simple',
    view: pick(VIEWS, query.get('view')) ?? 'cards',
    // The `windows` scenario is the Windows PC: its engines are the ones Windows offers too.
    platform: pick(PLATFORMS, query.get('platform')) ?? (scenario === 'windows' ? 'windows' : 'linux'),
    facts: pick(FACTS, query.get('facts')) ?? 'on',
    login: pick(LOGINS, query.get('login')) ?? 'entries',
    size: pick(SIZES, query.get('size')) ?? 'standard',
    switcher: query.get('switcher') === '1',
  };
}

/** The query string that asks for `options` (what the switcher navigates to). */
export function fixtureQuery(options: FixtureOptions): string {
  const query = new URLSearchParams({
    scenario: options.scenario,
    lang: options.lang,
    mode: options.mode,
    view: options.view,
  });
  if (options.theme !== null) query.set('theme', options.theme);
  if (options.platform !== 'linux' || options.scenario === 'windows') query.set('platform', options.platform);
  if (options.facts !== 'on') query.set('facts', options.facts);
  if (options.login !== 'entries') query.set('login', options.login);
  if (options.size !== 'standard') query.set('size', options.size);
  if (options.switcher) query.set('switcher', '1');
  return `?${query.toString()}`;
}
