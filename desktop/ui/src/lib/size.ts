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

/** {@link gbText} of a size in MiB, the unit of the daemon's memory figures. */
export function gbFromMib(i18n: I18n, mib: number): string {
  return gbText(i18n, mib / MIB_PER_GIB);
}
