// Sizes of memory and files as the window says them: one unit, GB counted as GiB the way the
// daemon counts (MiB on the wire, bytes for files), and one rule for the fraction.
import type { I18n } from '../i18n';
import { NBSP } from '../i18n';

export const MIB_PER_GIB = 1024;
export const BYTES_PER_GIB = 1024 ** 3;

/** A size in GB the way a person reads it: `21.4 GB`, and `32 GB` or `100 GB` without a fraction of nothing. */
export function gbText(i18n: I18n, gb: number): string {
  const digits = Number.isInteger(gb) || gb >= 100 ? 0 : 1;
  return `${i18n.format.number(gb, digits)}${NBSP}${i18n.t('unit.gigabyte')}`;
}

/**
 * Parts in MiB as GB to one decimal that add up to their sum rounded the same way: each part is
 * rounded down and the tenths left over go to the parts with the largest remainders. A legend whose
 * parts were rounded each on its own read "30,2" over "27,8 + 2,5" (WIN-290).
 */
export function tenthsOf(partsMib: readonly number[]): number[] {
  const scaled = partsMib.map((mib) => (Math.max(0, mib) / MIB_PER_GIB) * 10);
  const tenths = scaled.map((value) => Math.floor(value));
  let left = Math.round(scaled.reduce((sum, value) => sum + value, 0)) - tenths.reduce((sum, value) => sum + value, 0);
  const order = scaled.map((value, index) => ({ index, rest: value - Math.floor(value) })).sort((a, b) => b.rest - a.rest);
  for (const { index } of order) {
    if (left <= 0) break;
    tenths[index] = (tenths[index] ?? 0) + 1;
    left -= 1;
  }
  return tenths.map((value) => value / 10);
}

/** {@link gbText} of a size in MiB, the unit of the daemon's memory figures. */
export function gbFromMib(i18n: I18n, mib: number): string {
  return gbText(i18n, mib / MIB_PER_GIB);
}

/**
 * Where a launch's memory stands, figures first and in one form wherever the window says it:
 * `24 GB graphics card · 26 GB system memory`, and the card alone when nothing goes to system
 * memory. Sizes in GB; the verdict ("Fits", "Does not fit") is said beside it, never in it.
 */
export function placementText(i18n: I18n, cardGb: number, ramGb: number): string {
  const card = i18n.t('placement.card', { size: gbText(i18n, cardGb) });
  if (ramGb <= 0) return card;
  return `${card} · ${i18n.t('placement.ram', { size: gbText(i18n, ramGb) })}`;
}

/** {@link placementText} of sizes in MiB, the unit of the daemon's memory figures. */
export function placementFromMib(i18n: I18n, cardMib: number, ramMib: number): string {
  return placementText(i18n, cardMib / MIB_PER_GIB, ramMib / MIB_PER_GIB);
}
