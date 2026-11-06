// The exact memory size the Expert view takes by typing: any positive whole number of tokens per
// slot, up to the most the model can read where the page knows it, else up to what the catalog can
// hold. What was typed is a draft until it is a number the page accepts; a draft that is not one is
// named (and holds the apply back), and nothing of it is ever staged. Pure.

/** The most the catalog can hold for the total over the slots of a row (`context` is a `u32`). */
export const CATALOG_MAX_TOKENS = 4_294_967_295;

/** What a draft of the exact size comes to. */
export type ExactCheck =
  | { readonly kind: 'ok'; readonly tokens: number }
  /** Nothing typed yet: not a number, and not worth an error while the person is still typing. */
  | { readonly kind: 'empty' }
  /** Something other than digits: a sign, a point, a letter. */
  | { readonly kind: 'whole' }
  | { readonly kind: 'zero' }
  | { readonly kind: 'above'; readonly max: number };

/**
 * The most tokens one slot may have: the model's own ceiling when the preview states one (it is
 * for one slot, already widened by a rope scaling), else what the catalog holds over `slots`.
 */
export function ceilingOf(modelMax: number | null, slots: number): number {
  const catalog = Math.floor(CATALOG_MAX_TOKENS / Math.max(1, slots));
  return modelMax !== null && Number.isSafeInteger(modelMax) && modelMax > 0 ? Math.min(modelMax, catalog) : catalog;
}

/** Digits with the spaces a group of thousands is written with (a plain, a no-break or a thin space) taken out. */
function digitsOf(text: string): string {
  return text.replace(/[\s\u00a0\u202f]/g, '');
}

/** What `text` comes to as an exact size of at most `max` tokens. */
export function checkExact(text: string, max: number): ExactCheck {
  const digits = digitsOf(text);
  if (digits === '') return { kind: 'empty' };
  if (!/^\d+$/.test(digits)) return { kind: 'whole' };
  const significant = digits.replace(/^0+/, '');
  if (significant === '') return { kind: 'zero' };
  // More digits than any ceiling has: no need to turn it into a number.
  if (significant.length > String(CATALOG_MAX_TOKENS).length) return { kind: 'above', max };
  const tokens = Number(significant);
  return tokens > max ? { kind: 'above', max } : { kind: 'ok', tokens };
}

/** The state of the exact-size field: what to show in it, what is wrong with it, and where the page is with it. */
export interface ExactEntry {
  /** The text of the field: what is being typed, else the memory the page shows. */
  readonly text: string;
  /** What is wrong with the draft, or `null` when there is none (or nothing is being typed). */
  readonly problem: Exclude<ExactCheck, { kind: 'ok' }> | null;
  /** What is typed is not in the page's memory yet: an invalid draft, or a valid one not taken over. */
  readonly open: boolean;
  /** The draft, as a number, when it is valid. */
  readonly pending: number | null;
  /** The most tokens the field takes. */
  readonly max: number;
  /** Whether `max` is the model's own ceiling (else it is only the catalog's). */
  readonly known: boolean;
}

export interface ExactInput {
  /** The draft, or `null` while nothing is being typed. */
  readonly draft: string | null;
  /** The memory the page shows, in tokens per slot, or `null` for a row that states none. */
  readonly shown: number | null;
  readonly max: number;
  readonly known: boolean;
}

export function exactEntryOf({ draft, shown, max, known }: ExactInput): ExactEntry {
  if (draft === null) return { text: shown === null ? '' : String(shown), problem: null, open: false, pending: null, max, known };
  const check = checkExact(draft, max);
  if (check.kind === 'ok') return { text: draft, problem: null, open: true, pending: check.tokens, max, known };
  return { text: draft, problem: check, open: true, pending: null, max, known };
}
