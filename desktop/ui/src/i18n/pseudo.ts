// The pseudo-locale (`xx`): English made longer and accented, so that the overflow checks have
// long text to break and a clipped string shows its brackets. `{placeholders}` are left alone.

const ACCENTS: Readonly<Record<string, string>> = {
  a: 'à',
  e: 'é',
  i: 'î',
  o: 'ö',
  u: 'ü',
  A: 'À',
  E: 'É',
  I: 'Î',
  O: 'Ö',
  U: 'Ü',
  c: 'ç',
  n: 'ñ',
};

/** How much longer than the original a pseudo value is, at least. */
export const PSEUDO_GROWTH = 1.4;

/**
 * One value in the pseudo-locale: letters accented, the whole wrapped in brackets, and filler
 * added after it. The filler is made of short words so that a long line can still break. The
 * result is always at least `PSEUDO_GROWTH` times as long as `text`.
 */
export function pseudo(text: string): string {
  const accented = text.replace(/\{\w+\}|[A-Za-z]/g, (piece) => (piece.startsWith('{') ? piece : (ACCENTS[piece] ?? piece)));
  const extra = Math.ceil(text.length * (PSEUDO_GROWTH - 1));
  const words = Math.ceil(extra / 4);
  const padding = Array.from({ length: words }, () => '~~~').join(' ');
  return `[${accented} ${padding}]`;
}

/** `catalog` with `change` applied to every string in it; the plural forms of a message are strings too. */
export function mapLeaves<T>(catalog: T, change: (text: string) => string): T {
  if (typeof catalog === 'string') return change(catalog) as T;
  if (typeof catalog !== 'object' || catalog === null) return catalog;
  const entries = Object.entries(catalog).map(([key, value]): [string, unknown] => [key, mapLeaves<unknown>(value, change)]);
  return Object.fromEntries(entries) as T;
}
