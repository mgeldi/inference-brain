// Narrowing and ordering the rows of the Models screen: the filter chips, the search and the sort.
// Pure and linear in the number of rows, so that a catalog of 150 stays within a frame.
import { collator } from '../../lib/intl';
import type { ModelItem } from './items';
import { comparatorOf, SORT_WORDS } from './orders';

export const FILTERS = ['all', 'ready', 'attention', 'archive'] as const;
export type Filter = (typeof FILTERS)[number];

export const SORTS = SORT_WORDS;
export type Sort = (typeof SORTS)[number];

export interface Counts {
  readonly all: number;
  readonly ready: number;
  readonly attention: number;
  /** The archived cards, counted on their own: they are in no other count, and `all` is their absence. */
  readonly archive: number;
}

/** How many rows each filter chip holds. */
export function countsOf(items: readonly ModelItem[]): Counts {
  let ready = 0;
  let attention = 0;
  let archive = 0;
  for (const item of items) {
    if (item.group === 'archived') {
      archive += 1;
      continue;
    }
    if (item.group === 'ready') ready += 1;
    if (item.group === 'attention') attention += 1;
  }
  return { all: items.length - archive, ready, attention, archive };
}

/**
 * The filters the control shows: "Braucht Aufmerksamkeit" and "Archiv" stand only while they hold a
 * row — a filter with nothing to show is noise, and the Archive filter has no meaning before the
 * first card was archived. "All" and "Ready to start" name the normal list and stay.
 */
export function visibleFilters(counts: Counts): readonly Filter[] {
  return FILTERS.filter((filter) => (filter === 'attention' || filter === 'archive' ? counts[filter] > 0 : true));
}

/**
 * The filter the screen is on: a filter that fell out of the control (its last row un-archived, its
 * last model given a verdict) cannot be current, and the screen falls back to "All".
 */
export function shownFilter(counts: Counts, current: Filter): Filter {
  return visibleFilters(counts).includes(current) ? current : 'all';
}

/** The words of a search: lower case, split on blanks. An empty search keeps every row. */
export function queryWords(query: string): readonly string[] {
  return query.toLowerCase().split(/\s+/).filter((word) => word !== '');
}

/** Whether every word of the search is somewhere in the row's key, name, alias, repository or file. */
export function matches(item: ModelItem, words: readonly string[]): boolean {
  return words.every((word) => item.haystack.includes(word));
}

/**
 * The filter's own rule: the Archive chip holds the archived cards alone, and every other chip holds
 * the rows the Archive chip does not — an archived card is in no normal list.
 */
function inFilter(item: ModelItem, filter: Filter): boolean {
  if (filter === 'archive') return item.group === 'archived';
  if (item.group === 'archived') return false;
  return filter === 'all' || item.group === filter;
}

/** The rows that are in `filter` and match `query`, in their order. */
export function narrow(items: readonly ModelItem[], filter: Filter, query: string): readonly ModelItem[] {
  const words = queryWords(query);
  return items.filter((item) => inFilter(item, filter) && matches(item, words));
}

/** `items` in the order `sort` names; rows that tie keep the catalog's order. */
export function ordered(items: readonly ModelItem[], sort: Sort, locale: string): readonly ModelItem[] {
  const collation = collator(locale, { numeric: true, sensitivity: 'base' });
  // The recommended order reads the figures of each row once up front (`orders.ts`), so that the sort
  // stays within the n log n of the rows it is given.
  const compare = comparatorOf(items, sort, collation);
  return items
    .map((item, index) => ({ item, index }))
    .sort((a, b) => compare(a.item, b.item) || a.index - b.index)
    .map(({ item }) => item);
}
