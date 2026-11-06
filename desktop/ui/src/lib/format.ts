// Number-to-CSS helpers; formatting numbers for people is the i18n layer's job, not this file's.

/** A percent width for a style attribute: `66.88%`. */
export function pct(value: number): string {
  return `${value.toFixed(2)}%`;
}

/** Whole pixels for a style attribute. */
export function px(value: number): string {
  return `${String(Math.round(value))}px`;
}
