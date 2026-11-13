// What the palette lists and how it ranks it. Pure: the component draws what these return. The
// palette searches what is on this PC (the pages, the catalog's models) and the window's main actions,
// each one a function the window already has (WIN-230): start or stop the model, switch to a model,
// add a model, open a section of the settings, copy the address for apps. Searching Hugging Face
// arrives with the download screens.
import type { Dashboard, ModelRow } from '../api';
import { RECOMMENDATION_ASK } from '../screens/wizard/nav';
import { MODELS, RECOMMENDATION, SETTINGS, WIZARD, type PageInfo } from './routes';

/** At most this many models are listed, so that a catalog of hundreds stays a short list. */
export const MAX_MODEL_RESULTS = 40;
/** With no query the list shows this many models: the running one first, then the catalog's order. */
export const SUGGESTED_MODELS = 8;

/** What a palette action does: one of the window's own functions. */
export type PaletteRun =
  | { readonly kind: 'start'; readonly model: string }
  | { readonly kind: 'stop' }
  | { readonly kind: 'go'; readonly path: string; readonly state?: unknown }
  | { readonly kind: 'copyAddress' };

/** What an action is called and found by, in the window's language. */
export interface ActionWords {
  readonly start: (model: string) => string;
  readonly stop: (model: string) => string;
  readonly switchTo: (model: string) => string;
  readonly startWords: string;
  readonly stopWords: string;
  readonly add: string;
  readonly addWords: string;
  readonly copyAddress: string;
  readonly copyWords: string;
  /** "Settings: Connection", and the words a section is found by ("key token address port"). */
  readonly section: (id: SectionId) => string;
  readonly sectionWords: (id: SectionId) => string;
}

/** The sections of the settings the palette opens, by their anchor ids (`screens/settings/sections`). */
export const PALETTE_SECTIONS = ['general', 'appearance', 'connection', 'cache', 'lease', 'energy', 'credentials', 'api', 'diagnostics', 'gateway'] as const;
export type SectionId = (typeof PALETTE_SECTIONS)[number];

export type PaletteEntry =
  | {
      readonly kind: 'page';
      readonly id: string;
      readonly page: PageInfo;
      readonly search: readonly string[];
      /** The location state the page opens with (the wizard's ask); none for an ordinary page. */
      readonly state?: unknown;
    }
  | {
      readonly kind: 'model';
      readonly id: string;
      readonly row: ModelRow;
      readonly running: boolean;
      readonly search: readonly string[];
    }
  | {
      readonly kind: 'action';
      readonly id: string;
      readonly label: string;
      readonly run: PaletteRun;
      readonly search: readonly string[];
      /** Listed only for a query: one per model or per section would crowd the empty palette. */
      readonly onQuery: boolean;
    };

/** Lower case, without accents, so that `fur` finds `für` and `Qwen` finds `qwen`. */
export function fold(text: string): string {
  return text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
}

/**
 * How well `query` matches one text: 0 for none, more for a better match. Every word of the query
 * has to match; a word at the start of the text beats a word at the start of a word beats one
 * inside a word.
 */
export function score(query: string, text: string): number {
  const words = fold(query).split(/\s+/).filter((word) => word !== '');
  const target = fold(text);
  if (words.length === 0) return 1;
  let total = 0;
  for (const word of words) {
    const at = target.indexOf(word);
    if (at < 0) return 0;
    if (at === 0) total += 3;
    else if (/[\s\-_./:]/.test(target.charAt(at - 1))) total += 2;
    else total += 1;
  }
  return total;
}

/** The entries that match, best first; equal scores keep their order. An empty query keeps all. */
export function filterEntries(entries: readonly PaletteEntry[], query: string): PaletteEntry[] {
  if (query.trim() === '') return [...entries];
  return entries
    .map((entry, index) => ({ entry, index, best: Math.max(0, ...entry.search.map((text) => score(query, text))) }))
    .filter((hit) => hit.best > 0)
    .sort((a, b) => b.best - a.best || a.index - b.index)
    .map((hit) => hit.entry);
}

/** The entries for the catalog's models: the running one is marked and sorts first. */
export function modelEntries(dashboard: Dashboard | null): PaletteEntry[] {
  if (dashboard === null) return [];
  const running = dashboard.status.model;
  const entries = dashboard.models.models.map((row): PaletteEntry => ({
    kind: 'model',
    id: `model:${row.key}`,
    row,
    running: row.key === running,
    search: [row.display_name, row.key, row.model_ref ?? '', row.backend, row.quant].filter((text) => text !== ''),
  }));
  return [...entries.filter((entry) => entry.kind === 'model' && entry.running), ...entries.filter((entry) => entry.kind === 'model' && !entry.running)];
}

/** The page entries; `labelOf` gives each page's shown name so that the search matches the language. */
export function pageEntries(pages: readonly PageInfo[], labelOf: (page: PageInfo) => string): PaletteEntry[] {
  return pages.map((page): PaletteEntry => ({ kind: 'page', id: `page:${page.path}`, page, search: [labelOf(page)] }));
}

/**
 * The way back to the setup's recommendation after the first setup: found by its own name and by
 * the setup's ("Setup", "Einrichtung"), it opens the wizard on the recommendation step.
 */
export function recommendationEntry(labelOf: (page: PageInfo) => string): PaletteEntry {
  return { kind: 'page', id: 'page:recommendation', page: RECOMMENDATION, search: [labelOf(RECOMMENDATION), labelOf(WIZARD)], state: RECOMMENDATION_ASK };
}

/** The model a start with nothing named loads: the catalog's default, else its first model. */
function startable(dashboard: Dashboard): ModelRow | undefined {
  const rows = dashboard.models.models;
  return rows.find((row) => row.key === dashboard.models.default_model) ?? rows[0];
}

/** A model's name as the palette shows it. */
function nameOf(row: ModelRow): string {
  return row.display_name === '' ? row.key : row.display_name;
}

/**
 * The actions: stop the model that runs or start the one a start would load, add a model, copy the
 * address for apps (`canCopy`: the port is known), and, for a query, switch to each other model and
 * open each section of the settings. With no dashboard there is no model to act on.
 */
export function actionEntries(dashboard: Dashboard | null, words: ActionWords, canCopy: boolean): PaletteEntry[] {
  const entries: PaletteEntry[] = [];
  const action = (id: string, label: string, run: PaletteRun, search: readonly string[], onQuery = false): void => {
    entries.push({ kind: 'action', id: `action:${id}`, label, run, search: [label, ...search], onQuery });
  };
  if (dashboard !== null) {
    const running = dashboard.models.models.find((row) => row.key === dashboard.status.model);
    const first = startable(dashboard);
    if (running !== undefined) action('stop', words.stop(nameOf(running)), { kind: 'stop' }, [words.stopWords]);
    else if (first !== undefined) action('start', words.start(nameOf(first)), { kind: 'start', model: first.key }, [words.startWords]);
    for (const row of dashboard.models.models) {
      if (row.key !== running?.key) action(`switch:${row.key}`, words.switchTo(nameOf(row)), { kind: 'start', model: row.key }, [], true);
    }
  }
  action('add', words.add, { kind: 'go', path: MODELS.path, state: ADD_MODEL_ASK }, [words.addWords]);
  if (canCopy) action('copy', words.copyAddress, { kind: 'copyAddress' }, [words.copyWords]);
  for (const id of PALETTE_SECTIONS) {
    action(`settings:${id}`, words.section(id), { kind: 'go', path: SETTINGS.path, state: { section: id } }, [words.sectionWords(id)], true);
  }
  return entries;
}

/** The location state that opens Models with "Add a model" open. */
export const ADD_MODEL_ASK = { add: true } as const;

/** Whether a location state asks Models to open "Add a model". */
export function asksToAdd(state: unknown): boolean {
  return typeof state === 'object' && state !== null && Reflect.get(state, 'add') === true;
}

/** The section of the settings a location state asks for, or `null`. */
export function askedSection(state: unknown): SectionId | null {
  if (typeof state !== 'object' || state === null) return null;
  const section: unknown = Reflect.get(state, 'section');
  return PALETTE_SECTIONS.find((id) => id === section) ?? null;
}
