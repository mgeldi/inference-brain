// The orders of the Models screen's sort menu, one comparator each. Pure: a comparator reads the
// served row and the verdict the card shows, never the clock or the network. A tie is the caller's
// to break (`list.ts` keeps the catalog's order), so a comparator returns 0 only for rows it cannot
// tell apart.
//
//   recommended  what runs well here first, the most parameters first (`recommended.ts` says how)
//   fit          the verdict of the cards, best first; inside a verdict the most parameters, then the
//                larger file, then the name
//   decode       the decode speed this PC measured, fastest first; rows not measured last, by name
//   prompt       the same for the prompt speed
//   name         alphabetical in the language of the page
//   size         the largest weights first
//   newest, oldest  the date the file arrived on this PC; a row without one last
import type { FitKind } from './fit';
import type { ModelItem } from './items';
import { measuredOf } from './measured';
import { parametersOf, recommendedKeyOf, type Recommended } from './recommended';

export type Compare = (a: ModelItem, b: ModelItem) => number;

/** The orders the menu offers. `list.ts` re-exports the list as `SORTS`. */
export const SORT_WORDS = ['recommended', 'fit', 'decode', 'prompt', 'name', 'size', 'newest', 'oldest'] as const;
export type SortWord = (typeof SORT_WORDS)[number];

/** Lower is listed first: the model that runs, then what fits, then what is stuck. */
const FIT_RANK: Readonly<Record<FitKind, number>> = {
  gpu: 1,
  system: 2,
  remote: 3,
  unknown: 3,
  'not-here': 5,
  damaged: 5,
  'engine-missing': 6,
  'too-big': 7,
};

/** The verdict group of a row: the live model first, a download after the unknown, then the card's verdict. */
export function fitRank(item: ModelItem): number {
  if (item.live !== null && item.live.kind !== 'failed') return 0;
  if (item.download !== null) return 4;
  return FIT_RANK[item.fit.kind];
}

const bySize = (item: ModelItem): number => item.row.artifact_bytes ?? -1;

/**
 * The fit order: the verdict group as the cards draw it, and inside a group the model with the most
 * total parameters first (`parametersOf`), then the larger file, then the name. Without the last
 * three the rows of a group would stand in the catalog's order, which is no order a person can read.
 */
function byFit(a: ModelItem, b: ModelItem, collator: Intl.Collator): number {
  return (
    fitRank(a) - fitRank(b) ||
    parametersOf(b.row) - parametersOf(a.row) ||
    bySize(b) - bySize(a) ||
    collator.compare(a.name, b.name)
  );
}

/**
 * The speed order: the average this PC measured (`measured.ts`), fastest first. A row without that
 * figure is listed after every row that has it, and those rows by name, as are rows that tie.
 */
function bySpeed(a: ModelItem, b: ModelItem, figure: 'decode' | 'prompt', collator: Intl.Collator): number {
  const left = measuredOf(a.row)?.[figure] ?? null;
  const right = measuredOf(b.row)?.[figure] ?? null;
  if (left !== right && (left === null || right === null)) return left === null ? 1 : -1;
  if (left !== null && right !== null && left !== right) return right - left;
  return collator.compare(a.name, b.name);
}

/**
 * The date a row's file arrived on the PC (`addedMs`, the file's modified time the product service
 * read of it), and a rank that puts a row **without** one after every dated row: a file that is not
 * here, a remote row and a file whose time cannot be read have no date to sort by.
 */
function byDate(a: ModelItem, b: ModelItem, newestFirst: boolean): number {
  const undated = Number(a.addedMs === null) - Number(b.addedMs === null);
  if (undated !== 0) return undated;
  if (a.addedMs === null || b.addedMs === null) return 0;
  return newestFirst ? b.addedMs - a.addedMs : a.addedMs - b.addedMs;
}

/** The rows that run well, by model file: the faster of its rows, and where the file first appears in the catalog. */
interface FileGroup {
  readonly tps: number;
  readonly first: number;
}

function groupsOf(items: readonly ModelItem[], keys: ReadonlyMap<ModelItem, Recommended>): ReadonlyMap<string, FileGroup> {
  const groups = new Map<string, FileGroup>();
  items.forEach((item, index) => {
    const key = keys.get(item);
    if (key?.runs !== true) return;
    const seen = groups.get(key.file);
    groups.set(key.file, seen === undefined ? { tps: key.tps, first: index } : { tps: Math.max(seen.tps, key.tps), first: seen.first });
  });
  return groups;
}

/**
 * The recommended order. The rows that run well come first: the most total parameters, then the
 * model file whose faster row is faster (a tie: the file that comes first in the catalog), so that
 * the variants of one file stay together; inside a file the larger context, then the faster decode.
 * The rest follows in the order `fit` gives.
 */
function recommended(items: readonly ModelItem[], collator: Intl.Collator): Compare {
  const keys = new Map(items.map((item) => [item, recommendedKeyOf(item)] as const));
  const groups = groupsOf(items, keys);
  return (a, b) => {
    const left = keys.get(a);
    const right = keys.get(b);
    if (left === undefined || right === undefined) return 0;
    if (left.runs !== right.runs) return left.runs ? -1 : 1;
    if (!left.runs) return byFit(a, b, collator);
    const one = groups.get(left.file);
    const other = groups.get(right.file);
    return (
      right.parameters - left.parameters ||
      (other?.tps ?? 0) - (one?.tps ?? 0) ||
      (one?.first ?? 0) - (other?.first ?? 0) ||
      right.context - left.context ||
      right.tps - left.tps
    );
  };
}

/** The comparator of `sort` over `items` (the recommended order reads the whole list once, to group the files). */
export function comparatorOf(items: readonly ModelItem[], sort: SortWord, collator: Intl.Collator): Compare {
  switch (sort) {
    case 'recommended':
      return recommended(items, collator);
    case 'fit':
      return (a, b) => byFit(a, b, collator);
    case 'decode':
    case 'prompt':
      return (a, b) => bySpeed(a, b, sort, collator);
    case 'size':
      return (a, b) => bySize(b) - bySize(a);
    case 'newest':
      return (a, b) => byDate(a, b, true);
    case 'oldest':
      return (a, b) => byDate(a, b, false);
    case 'name':
      return (a, b) => collator.compare(a.name, b.name);
  }
}
