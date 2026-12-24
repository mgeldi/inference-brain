// The rows of a model picker, narrowed and grouped: what a search keeps, which rows can be chosen,
// which row the keys move to. Pure and linear in the number of rows, so that a catalog of 150 stays
// within a frame while a person types. The picker draws what this returns; the adapter that makes
// a `PickerOption` out of a catalog row is `screens/models/pick.ts`.
import type { GlyphName } from '../state/glyphs';

/** The word at the right edge of a row, and how loud it is: the row that is loaded, or why a row cannot start. */
export interface PickerMark {
  readonly text: string;
  readonly tone: 'good' | 'quiet';
}

/** One model as the picker shows it. Every string is final: the picker holds no words of its own for a row. */
export interface PickerOption {
  readonly key: string;
  readonly name: string;
  /** Quant, context and engine as shown, in this order. */
  readonly facts: readonly string[];
  readonly glyph: GlyphName;
  /** The word at the right edge; `null` for a row that is ready and idle (its glyph and a hidden word say so). */
  readonly mark: PickerMark | null;
  /** The model can start on this PC now. */
  readonly ready: boolean;
  /** The model is loaded, loading or asleep: it is listed first. */
  readonly running: boolean;
  /** The row is shown but cannot be chosen (the host would only refuse it). */
  readonly locked: boolean;
  /** What a search reads: lower case. */
  readonly search: string;
}

/** The words of a search: lower case, split on blanks. An empty search keeps every row. */
export function searchWords(query: string): readonly string[] {
  return query.toLowerCase().split(/\s+/).filter((word) => word !== '');
}

/** Lower case with only letters and digits, so that `Q4_K_M`, `q4 k m` and `q4km` read the same. */
export function compact(text: string): string {
  return text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '');
}

/** The text a search reads for a row: its name, key, quant, context and engine, in lower case. */
export function searchTextOf(parts: readonly string[]): string {
  return parts.join('\n').toLowerCase();
}

/** Whether every word of the search is somewhere in the row (as written, or with the punctuation left out). */
export function matches(option: Pick<PickerOption, 'search'>, words: readonly string[]): boolean {
  if (words.length === 0) return true;
  const squeezed = compact(option.search);
  return words.every((word) => option.search.includes(word) || squeezed.includes(compact(word)));
}

/** The rows a search keeps, in their order. */
export function narrowed(options: readonly PickerOption[], query: string): readonly PickerOption[] {
  const words = searchWords(query);
  return words.length === 0 ? options : options.filter((option) => matches(option, words));
}

/** What the list shows: the row the field holds when it cannot start, the rows that can, and the ones behind the toggle. */
export interface PickerView {
  /** The row that is chosen now, when it cannot start (it stays visible, apart from both groups); else `null`. */
  readonly held: PickerOption | null;
  readonly ready: readonly PickerOption[];
  readonly notReady: readonly PickerOption[];
}

/**
 * The rows for `query`. The rows that can start come first, the loaded one at the top; the rows that
 * cannot sit apart. The row that is chosen now stays visible even when it cannot start, on top and
 * in no group, so that the person sees what the field holds without opening the toggle.
 */
export function viewOf(options: readonly PickerOption[], query: string, value: string): PickerView {
  const found = narrowed(options, query);
  let held: PickerOption | null = null;
  const ready: PickerOption[] = [];
  const notReady: PickerOption[] = [];
  for (const option of found) {
    if (option.ready) ready.push(option);
    else if (option.key === value) held = option;
    else notReady.push(option);
  }
  // A stable sort: the loaded row first, the rest in the catalog's order.
  const order = ready.map((option, index) => ({ option, index })).sort((a, b) => Number(b.option.running) - Number(a.option.running) || a.index - b.index);
  return { held, ready: order.map(({ option }) => option), notReady };
}

/** The rows in the order they are drawn and walked: the held row, the rows that can start, then the ones behind the toggle when shown. */
export function rowsOf(view: PickerView, showNotReady: boolean): readonly PickerOption[] {
  return [...(view.held === null ? [] : [view.held]), ...view.ready, ...(showNotReady ? view.notReady : [])];
}

/**
 * How many rows the panel keeps room for while a search narrows it: what the list holds with no
 * search, with the rows behind the toggle when they are shown. A panel that shrinks as the person
 * types moves under the pointer (it is placed again a frame or more after its content changed, and
 * it may swap sides), so it keeps this size, and what a search leaves is drawn at its top.
 */
export function roomRows(options: readonly PickerOption[], value: string, showNotReady: boolean): number {
  const all = viewOf(options, '', value);
  return all.ready.length + (all.held === null ? 0 : 1) + (showNotReady ? all.notReady.length : 0);
}

/** Whether some row of the catalog sits behind the toggle: the toggle row stays then, whatever the search keeps. */
export function hasNotReady(options: readonly PickerOption[], value: string): boolean {
  return viewOf(options, '', value).notReady.length > 0;
}

/** Whether `option` can be picked. */
export function canChoose(option: PickerOption): boolean {
  return !option.locked;
}

/**
 * The index `step` rows from `from` among `rows`, skipping the ones that cannot be chosen; `null`
 * when none can. `from` of -1 starts before the first row. With `wrap` the walk goes round the ends
 * (the arrow keys), without it stops at them (Page Up and Page Down).
 */
export function stepIndex(rows: readonly PickerOption[], from: number, step: 1 | -1, wrap = true): number | null {
  const count = rows.length;
  for (let taken = 1; taken <= count; taken += 1) {
    const at = from + step * taken;
    if (!wrap && (at < 0 || at >= count)) return null;
    const option = rows[((at % count) + count) % count];
    if (option !== undefined && canChoose(option)) return ((at % count) + count) % count;
  }
  return null;
}

/** The index a page key (Page Up, Page Down) lands on: `by` rows away, or the last one that can be chosen before an end. */
export function pageIndex(rows: readonly PickerOption[], from: number, step: 1 | -1, by: number): number {
  let at = from;
  for (let taken = 0; taken < by; taken += 1) {
    const next = stepIndex(rows, at, step, false);
    if (next === null) break;
    at = next;
  }
  return at;
}

/** The index `rows` start the keys at: the row that is chosen now if it is listed and can be chosen, else the first that can. */
export function startIndex(rows: readonly PickerOption[], value: string): number | null {
  const held = rows.findIndex((option) => option.key === value && canChoose(option));
  return held >= 0 ? held : stepIndex(rows, -1, 1);
}
