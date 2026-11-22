// The Memory slider: the stops it snaps to, the anchors under them, the plain consequence of a
// value ("about 150,000 words"), and where the running launch stands on it. The stops are the
// slider's own ladder, a control's affordance and not a fact about the model: the value the catalog
// has and the value the engine runs with are added when they are not on it, so neither is ever out
// of reach. The ladder ends at 256K unless a ceiling the model is known to reach says more: 512K and
// 1M are on it only under such a ceiling (a model that states that length itself, or an extension
// the library offers for it: `reach.ts`). The stops are spaced evenly and each is twice the one
// before it (200K aside), so the track is a log scale: 4K to 1M stay readable on one line.
import type { Dashboard, ModelRow } from '../../api';
import type { ProfilePreview } from '../../api/preview';
import { slotFactor } from './apply';
import { KNOB, valueOf } from './knobs';
import { TOKENS_PER_K } from '../../lib/tokens';

export { TOKENS_PER_K };

/** The ladder of the slider. */
export const LADDER: readonly number[] = [
  4 * TOKENS_PER_K,
  8 * TOKENS_PER_K,
  16 * TOKENS_PER_K,
  32 * TOKENS_PER_K,
  64 * TOKENS_PER_K,
  128 * TOKENS_PER_K,
  200 * TOKENS_PER_K,
  256 * TOKENS_PER_K,
];

/** The stops past the ladder: offered only under a known ceiling that reaches them (`stopsFor`). */
export const LONG_LADDER: readonly number[] = [512 * TOKENS_PER_K, 1024 * TOKENS_PER_K];

/** The everyday anchors under the ladder: a chat, a report, a book, a bookshelf. */
export const ANCHORS = [
  { tokens: 8 * TOKENS_PER_K, word: 'chat' },
  { tokens: 64 * TOKENS_PER_K, word: 'report' },
  { tokens: 200 * TOKENS_PER_K, word: 'book' },
  { tokens: 1024 * TOKENS_PER_K, word: 'shelf' },
] as const;

export type AnchorWord = (typeof ANCHORS)[number]['word'];

/** English words of text one token is worth, the figure the plain consequence is worked from. */
const WORDS_PER_TOKEN = 0.75;
const WORDS_STEP = 1000;

/**
 * The stops of the slider: the ladder plus the given values, each once, in order. Zero and below are
 * dropped. With a `ceiling` (the longest memory the model is known to reach: the length its file
 * states widened by a rope scaling of the row, or the end of the extension the library offers), the
 * ladder stops past it are left out, the ceiling itself is a stop (a longer memory reserves its
 * cache on the card while the engine caps every slot at the ceiling anyway), and the long stops
 * (512K, 1M) are on the ladder up to it; without a ceiling the ladder ends at 256K. `offered` are
 * the stops of an extension (`reach.ts`), taken as they are. A given value past the ceiling (the
 * row's own, or the running launch's) stays reachable.
 */
export function stopsFor(extra: readonly (number | null)[], ceiling: number | null = null, offered: readonly number[] = []): readonly number[] {
  const cap = ceiling !== null && Number.isSafeInteger(ceiling) && ceiling > 0 ? ceiling : null;
  const all = new Set<number>(cap === null ? LADDER : [...LADDER, ...LONG_LADDER].filter((stop) => stop <= cap));
  if (cap !== null) all.add(cap);
  for (const stop of offered) {
    if (Number.isSafeInteger(stop) && stop > 0) all.add(stop);
  }
  for (const value of extra) {
    if (value !== null && Number.isInteger(value) && value > 0) all.add(value);
  }
  return [...all].sort((a, b) => a - b);
}

/** The index of `value` among `stops`, or of the nearest stop when it is not one. */
export function indexOfStop(stops: readonly number[], value: number): number {
  let best = 0;
  stops.forEach((stop, index) => {
    if (Math.abs(stop - value) < Math.abs((stops[best] ?? 0) - value)) best = index;
  });
  return best;
}

/** Whole thousands of words a context holds, rounded: 204,800 tokens is about 154,000 words. */
export function wordsOf(tokens: number): number {
  return Math.max(WORDS_STEP, Math.round((tokens * WORDS_PER_TOKEN) / WORDS_STEP) * WORDS_STEP);
}

/** The thing a context of this size holds, as a word of the catalog: short chat, chapter, report, book. */
export type Holds = 'chat' | 'chapter' | 'report' | 'book' | 'books';

export function holdsOf(tokens: number): Holds {
  if (tokens < 16 * TOKENS_PER_K) return 'chat';
  if (tokens < 64 * TOKENS_PER_K) return 'chapter';
  if (tokens < 160 * TOKENS_PER_K) return 'report';
  if (tokens < 384 * TOKENS_PER_K) return 'book';
  return 'books';
}

/** A whole number of tokens from a knob's value, or `null` when it states none. */
export function tokensOf(value: string | null): number | null {
  if (value === null || !/^\d+$/.test(value)) return null;
  const tokens = Number(value);
  return Number.isSafeInteger(tokens) && tokens > 0 ? tokens : null;
}

function positive(value: number | null): number | null {
  return value !== null && Number.isSafeInteger(value) && value > 0 ? value : null;
}

/**
 * The memory the row is set up with, which is what the Memory control shows whether it can change
 * it or not: the figure the launch reads for it, else the row's memory per slot, else the row's
 * memory shared out the way its slots share it (the catalog's `context` of a row that divides it is
 * the total over its slots). `null` only for a row that states none (a memory of 0 is none). It is
 * never a stop of the slider: the smallest stop is not a fact about a row.
 */
export function configuredContext(row: ModelRow, preview: ProfilePreview | null): number | null {
  return tokensOf(valueOf(preview, KNOB.context)) ?? positive(row.slot_context) ?? sharedOut(row);
}

/**
 * The memory of one slot from the catalog's memory: all of it, or its share for a row that divides
 * it among its slots (llama.cpp's `split_evenly`). A row that divides it among a number of slots
 * nobody has said yet has no share to show: the total is not the memory of one slot.
 */
function sharedOut(row: ModelRow): number | null {
  if (row.slot_policy === 'split_evenly' && row.effective_slots === null) return null;
  return positive(Math.floor(row.context / slotFactor(row)));
}

function wholeOf(value: unknown): number | null {
  const tokens = typeof value === 'string' ? Number(value) : typeof value === 'number' ? value : Number.NaN;
  return Number.isSafeInteger(tokens) && tokens > 0 ? tokens : null;
}

/**
 * The memory one slot of the running launch has, when `key` is the model that runs: what the
 * server reports for its first slot, else the context its launch was given over the slots it was
 * given. `null` for a model that does not run, or a launch that reports neither.
 */
export function runningContext(dashboard: Pick<Dashboard, 'status' | 'runtime'> | null, key: string): number | null {
  if (dashboard?.status.model !== key || dashboard.status.state !== 'running') return null;
  const reported = wholeOf(dashboard.runtime?.slots[0]?.n_ctx);
  if (reported !== null) return reported;
  const params = dashboard.runtime?.primary.launch_params ?? {};
  const total = wholeOf(params.context);
  if (total === null) return null;
  if (dashboard.runtime?.primary.args.includes('--slot-full-context') === true) return total;
  const slots = wholeOf(params.parallel) ?? 1;
  return Math.floor(total / slots);
}
