// What the palette lists and how it ranks it. Pure: the component draws what these return. The
// palette searches what is on this PC (the pages and the catalog's models); searching Hugging Face
// arrives with the download screens.
import type { Dashboard, ModelRow } from '../api';
import { RECOMMENDATION_ASK } from '../screens/wizard/nav';
import { RECOMMENDATION, WIZARD, type PageInfo } from './routes';

/** At most this many models are listed, so that a catalog of hundreds stays a short list. */
export const MAX_MODEL_RESULTS = 40;
/** With no query the list shows this many models: the running one first, then the catalog's order. */
export const SUGGESTED_MODELS = 8;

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
