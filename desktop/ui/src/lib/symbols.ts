// Punctuation that is part of the layout, not of a sentence: separators and masks. They are not
// translated, and keeping them here means a component holds no string literal at all.

/** Between the entries of a precedence ladder. */
export const CHEVRON_SEPARATOR = '›';
/** Between a parent and a child in a breadcrumb. */
export const SLASH_SEPARATOR = '/';
/** The character of a masked secret. */
export const MASK_BULLET = '•';
/** Joins a state label to a fact it qualifies (`Downloading · 38 %`). */
export const MIDDLE_DOT = '·';
/** An empty value in a field that has none. */
export const DASH = '\u2013';
/** Opens a quotation in a reason line. */
export const ELLIPSIS = '…';
/** The key-cap arrows. */
export const ARROW_UP = '↑';
export const ARROW_DOWN = '↓';
/** A plain space between two inline parts. */
export const SPACE = ' ';
export const ARROW_LEFT = '\u2190';
export const ARROW_RIGHT = '\u2192';
/** Stands for a number that is not there. */
export const EN_DASH = '\u2013';
/** "Less than", before an amount too small to show as it is: `< €0.001`. */
export const LESS_THAN = '<';
