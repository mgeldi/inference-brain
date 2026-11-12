// The quantisation a row names, as a person reads it: the daemon's word `unspecified` (a file whose
// name states none) is no quantisation and is never shown (WIN-54, WIN-140). One home for the rule.
import type { ModelRow } from '../api';

/** The row's quantisation, trimmed; `''` when it states none. */
export function shownQuant(row: Pick<ModelRow, 'quant'>): string {
  const quant = row.quant.trim();
  return quant === 'unspecified' ? '' : quant;
}
