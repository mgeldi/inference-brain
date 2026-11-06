// The log view's data: a window of the daemon's lines that never grows past `LOG_CAP`, the filters
// (source, level, search) and the sources the lines name. Pure.
import type { LogLine } from '../../api/activity';

/** The most lines the view keeps: the live tail drops the oldest ones past this. */
export const LOG_CAP = 300;
/** How many lines one read asks for. */
export const LOG_READ = 200;

export type LevelFilter = 'info' | 'warn' | 'error';

const RANK: Readonly<Record<LogLine['level'], number>> = { info: 0, warn: 1, error: 2, unknown: 0 };
const NEEDED: Readonly<Record<LevelFilter, number>> = { info: 0, warn: 1, error: 2 };

/** The id of the newest line, or `null` while there is none: what the next read asks "after". */
export function lastId(lines: readonly LogLine[]): number | null {
  return lines.at(-1)?.id ?? null;
}

/**
 * `incoming` (oldest first) appended to `current` (oldest first). A line the view has already (the
 * same id, or an older one) is not added twice, and only the newest `cap` lines are kept: a tail
 * that runs for a week holds as many lines as one that has run a minute.
 */
export function appendCapped(current: readonly LogLine[], incoming: readonly LogLine[], cap: number = LOG_CAP): readonly LogLine[] {
  const seen = lastId(current);
  const fresh = incoming.filter((line) => seen === null || line.id > seen);
  if (fresh.length === 0) return current;
  const merged = [...current, ...fresh];
  return merged.length > cap ? merged.slice(merged.length - cap) : merged;
}

export interface LogFilter {
  /** One source, or `null` for all. */
  readonly source: string | null;
  /** This level and the ones above it. */
  readonly level: LevelFilter;
  readonly search: string;
}

/** The lines a filter lets through, oldest first. The search reads the message and the source, any case. */
export function filterLog(lines: readonly LogLine[], filter: LogFilter): readonly LogLine[] {
  const needle = filter.search.trim().toLowerCase();
  return lines.filter(
    (line) =>
      (filter.source === null || line.source === filter.source) &&
      RANK[line.level] >= NEEDED[filter.level] &&
      (needle === '' || line.message.toLowerCase().includes(needle) || line.source.toLowerCase().includes(needle)),
  );
}

/** The daemon's own lines come first in the source list; the others follow in alphabetical order. */
const FIRST_SOURCE = 'daemon';

/** The sources the lines name, once each: the daemon first, then the rest alphabetically. */
export function sourcesOf(lines: readonly LogLine[]): readonly string[] {
  const names = [...new Set(lines.map((line) => line.source).filter((source) => source !== ''))];
  return names.sort((a, b) => (a === FIRST_SOURCE ? -1 : b === FIRST_SOURCE ? 1 : a.localeCompare(b, 'en', { sensitivity: 'base' })));
}
