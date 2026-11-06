// How long a download takes at the line rate the window works every estimate out at: the one of the
// recommended pairs (`reference_mbit` of the library, 100 Mbit/s), so that a model and an engine
// are judged on the same line. An estimate, never a promise: the words say "about".
import type { I18n } from '../i18n';
import { DEFAULT_REFERENCE_MBIT } from '../api/pairs';

const SECONDS_PER_MINUTE = 60;
const MS_PER_SECOND = 1000;
const BITS_PER_BYTE = 8;
const BITS_PER_MBIT = 1_000_000;

/** From this long on a download is worth a word of warning: what is cancelled in the middle is a waste. */
const LONG_SECONDS = 30;

/** The line rate, in Mbit/s, that downloads are worked out at. */
export const REFERENCE_MBIT = DEFAULT_REFERENCE_MBIT;

/** Whole seconds `bytes` take at `mbit` megabits a second, rounded up (the library's `download_seconds`). */
export function secondsAt(bytes: number, mbit: number = REFERENCE_MBIT): number {
  return Math.ceil((Math.max(0, bytes) * BITS_PER_BYTE) / (mbit * BITS_PER_MBIT));
}

/** Whether `bytes` take at least half a minute at the reference line rate. */
export function isLongDownload(bytes: number): boolean {
  return secondsAt(bytes) >= LONG_SECONDS;
}

/** The time a download takes: whole minutes from one minute on, so an estimate never reads "24 min 45 s". */
export function downloadTime(i18n: I18n, seconds: number): string {
  const rounded = seconds >= SECONDS_PER_MINUTE ? Math.ceil(seconds / SECONDS_PER_MINUTE) * SECONDS_PER_MINUTE : seconds;
  return i18n.format.duration(rounded * MS_PER_SECOND);
}

/** `746.6 MB · about 2 min at 100 Mbit/s`: the size (as the caller writes sizes) and the time at the reference line rate. */
export function downloadLine(i18n: I18n, bytes: number, size: string): string {
  return i18n.t('wizard.recommend.download.size', { size, time: downloadTime(i18n, secondsAt(bytes)), mbit: REFERENCE_MBIT });
}
