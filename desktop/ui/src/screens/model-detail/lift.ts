// The one question the page asks about the raw arguments (F6): does this edit really change them?
// The producer of the preview (`argv_diff` in `src/desktop/preview.rs`) answers whenever a typed edit
// writes into the profile — a setting that takes a raw argument over is "lifted" — and the row's
// argument list can come back exactly as it went in. The page then has nothing to show: the dialog
// "The arguments of this model change once" would read "Before: no arguments / After: no arguments".
// So the page asks the question itself, and `lift_required` is only shown when the two token lists
// differ. Pure, so that both directions of the answer are a test.
import type { ArgvDiff } from '../../api/preview';

/**
 * Whether the two sides name the same arguments. The order of a row's `args` says nothing about the
 * launch — a lift only takes arguments out of the list, the rest keeps its place, and the engine
 * parses each option on its own — so a reordering is no change. How often a token stands in the list
 * is a change: an option stated twice is not the command where it is stated once.
 */
function sameArguments(from: readonly string[], to: readonly string[]): boolean {
  const counts = new Map<string, number>();
  for (const token of from) counts.set(token, (counts.get(token) ?? 0) + 1);
  for (const token of to) counts.set(token, (counts.get(token) ?? 0) - 1);
  for (const count of counts.values()) {
    if (count !== 0) return false;
  }
  return true;
}

/** Whether the preview's one-time change of the arguments is worth a dialog: the two lists differ. */
export function showsLiftDialog(lift: ArgvDiff | null): boolean {
  return lift !== null && !sameArguments(lift.from, lift.to);
}
