// Numbers, sizes, durations and times for people, through `Intl` with the UI locale. A unit is
// always preceded by a no-break space, so a value never parts from its unit at a line end, and
// the German decimal comma comes from `Intl`. The unit words come from the catalog (`unit.*`).
import { dateTimeFormat, listFormat, numberFormat } from '../lib/intl';

/** The no-break space between a value and its unit. */
export const NBSP = ' ';

/** The words a formatter needs from the catalog. */
export interface FormatUnits {
  readonly byte: string;
  readonly kilobyte: string;
  readonly megabyte: string;
  readonly gigabyte: string;
  readonly terabyte: string;
  readonly day: string;
  readonly hour: string;
  readonly minute: string;
  readonly second: string;
  readonly millisecond: string;
  readonly now: string;
}

export interface Format {
  /** `27,4` in German, `27.4` in English: `digits` fraction digits at most. */
  number(value: number, digits?: number): string;
  /** A rate such as tokens per second: a whole number as it is, else one fraction digit (`130`, `61,2`). */
  rate(value: number): string;
  /** A fraction as a percentage (`0.5` is `50 %`). */
  percent(fraction: number): string;
  /** A size in bytes, 1024 to the unit, as the hardware world counts memory: `27,4 GB`. */
  bytes(count: number): string;
  /** A span of time with at most two parts: `2 h 14 min`, `38 s`, `3 days 4 h` (a day is written out). */
  duration(milliseconds: number): string;
  /** The same span, told to a tenth while it is under ten seconds: `1,9 s`, `12 s`, `4 min 12 s`. */
  durationExact(milliseconds: number): string;
  /** How long ago something was, compact: `now`, `34 s`, `2 min`, `3 h`, `4 d`. */
  ago(milliseconds: number): string;
  /** The time of day on a 24-hour clock: `14:31`. */
  clock(epochMs: number): string;
  /** `a, b and c` in the UI language. */
  list(items: readonly string[]): string;
}

/** The `Intl` locale tag of a UI language; the pseudo-locale reads like English. */
export function intlLocale(language: 'en' | 'de' | 'xx'): string {
  return language === 'de' ? 'de-DE' : 'en-US';
}

const SECOND = 1000;
const TEN_SECOND = 10 * SECOND;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const KIB = 1024;

function withUnit(value: string, unit: string): string {
  return `${value}${NBSP}${unit}`;
}

/** The format helpers of a locale, with the unit words of its catalog. */
export function createFormat(locale: string, units: FormatUnits): Format {
  const number = (value: number, digits = 0): string =>
    numberFormat(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value);
  const whole = (value: number): string => number(Math.floor(value));
  const part = (value: number, unit: string): string => withUnit(whole(value), unit);
  // Days take the catalog's abbreviation like hours and minutes ("3 d 4 h", "3 Tg. 4 Std."): a written
  // German plural ("3 Tage") breaks the sentence it stands in ("seit 3 Tagen"), an abbreviation has no case.
  const dayPart = (value: number): string => part(value, units.day);

  const bytes = (count: number): string => {
    const steps = [units.byte, units.kilobyte, units.megabyte, units.gigabyte, units.terabyte];
    let value = Math.max(0, count);
    let step = 0;
    while (value >= KIB && step < steps.length - 1) {
      value /= KIB;
      step += 1;
    }
    // Whole bytes and kilobytes need no fraction; a size in MB or more has one digit.
    return withUnit(number(value, step <= 1 ? 0 : 1), steps[step] ?? units.byte);
  };

  const duration = (milliseconds: number): string => {
    const ms = Math.max(0, milliseconds);
    if (ms < MINUTE) return part(ms / SECOND, units.second);
    if (ms < HOUR) {
      const minutes = Math.floor(ms / MINUTE);
      const seconds = Math.floor((ms % MINUTE) / SECOND);
      // Past ten minutes the seconds are noise.
      return minutes < 10 && seconds > 0 ? `${part(minutes, units.minute)} ${part(seconds, units.second)}` : part(minutes, units.minute);
    }
    if (ms < DAY) {
      const hours = Math.floor(ms / HOUR);
      const minutes = Math.floor((ms % HOUR) / MINUTE);
      return minutes > 0 ? `${part(hours, units.hour)} ${part(minutes, units.minute)}` : part(hours, units.hour);
    }
    const days = Math.floor(ms / DAY);
    const hours = Math.floor((ms % DAY) / HOUR);
    return hours > 0 ? `${dayPart(days)} ${part(hours, units.hour)}` : dayPart(days);
  };

  // A step of a start is worth its tenths: the memory that came back in 1,9 s is not "1 s" to a person
  // reading what the machine just did. Past ten seconds the parts of `duration` say enough.
  const durationExact = (milliseconds: number): string => {
    const ms = Math.max(0, milliseconds);
    return ms < TEN_SECOND ? withUnit(number(ms / SECOND, 1), units.second) : duration(ms);
  };

  const ago = (milliseconds: number): string => {
    const ms = Math.max(0, milliseconds);
    if (ms < 5 * SECOND) return units.now;
    if (ms < MINUTE) return part(ms / SECOND, units.second);
    if (ms < HOUR) return part(ms / MINUTE, units.minute);
    if (ms < DAY) return part(ms / HOUR, units.hour);
    return part(ms / DAY, units.day);
  };

  const clock = (epochMs: number): string =>
    dateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(epochMs);

  return {
    number,
    rate: (value) => number(value, Number.isInteger(value) ? 0 : 1),
    percent: (fraction) => numberFormat(locale, { style: 'percent', maximumFractionDigits: 0 }).format(fraction),
    bytes,
    duration,
    durationExact,
    ago,
    clock,
    list: (items) => listFormat(locale, { style: 'long', type: 'conjunction' }).format(items),
  };
}
