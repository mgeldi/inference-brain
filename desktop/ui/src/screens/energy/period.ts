// The periods of the Energy page: a day, a week (Monday to Sunday), a month, a year, or two dates the
// person picks. Each is a range of whole local days, as milliseconds since the epoch, and the width
// of the buckets the page asks the daemon for: hours for a day, days for a week and a month, months
// for a year. ‹ and › step to the period before and after; "This …" returns to the one that holds
// now. Pure: the clock is a parameter, and the calendar is the machine's (`Date`), so a day with a
// daylight-saving change has 23 or 25 hours and the page does not mind.
import type { EnergyStep } from '../../api/energy';
import type { I18n } from '../../i18n';
import { dateTimeFormat } from '../../lib/intl';

export type PeriodKind = 'day' | 'week' | 'month' | 'year' | 'custom';

export const PERIOD_KINDS: readonly PeriodKind[] = ['day', 'week', 'month', 'year', 'custom'];

/** A custom period of at most this many days is read by the hour. */
export const CUSTOM_HOURLY_DAYS = 2;
/** A custom period of at most this many days is read by the day; a longer one by the month. */
export const CUSTOM_DAILY_DAYS = 92;

export interface Period {
  readonly kind: PeriodKind;
  /** The first moment of the period: local midnight of its first day. */
  readonly fromMs: number;
  /** The first moment after it: local midnight after its last day. */
  readonly toMs: number;
  /** The width of the buckets the page asks for. */
  readonly step: EnergyStep;
}

const HOUR_MS = 60 * 60_000;
const DAY_MS = 24 * HOUR_MS;

function midnight(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate());
}

function addDays(date: Date, days: number): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days);
}

/** The period of `kind` that holds `anchorMs`. A custom period is made by `customPeriod`, not here. */
export function periodOf(kind: Exclude<PeriodKind, 'custom'>, anchorMs: number): Period {
  const anchor = midnight(new Date(anchorMs));
  switch (kind) {
    case 'day':
      return { kind, fromMs: anchor.getTime(), toMs: addDays(anchor, 1).getTime(), step: '1h' };
    case 'week': {
      const monday = addDays(anchor, -((anchor.getDay() + 6) % 7));
      return { kind, fromMs: monday.getTime(), toMs: addDays(monday, 7).getTime(), step: '1d' };
    }
    case 'month':
      return {
        kind,
        fromMs: new Date(anchor.getFullYear(), anchor.getMonth(), 1).getTime(),
        toMs: new Date(anchor.getFullYear(), anchor.getMonth() + 1, 1).getTime(),
        step: '1d',
      };
    case 'year':
      return { kind, fromMs: new Date(anchor.getFullYear(), 0, 1).getTime(), toMs: new Date(anchor.getFullYear() + 1, 0, 1).getTime(), step: '1mo' };
  }
}

/** The period of the same kind `direction` periods away (‹ is -1, › is +1). A custom period does not step. */
export function shift(period: Period, direction: -1 | 1): Period {
  if (period.kind === 'custom') return period;
  const start = new Date(period.fromMs);
  const anchor = {
    day: addDays(start, direction),
    week: addDays(start, 7 * direction),
    month: new Date(start.getFullYear(), start.getMonth() + direction, 1),
    year: new Date(start.getFullYear() + direction, 0, 1),
  }[period.kind];
  return periodOf(period.kind, anchor.getTime());
}

/** Whether the period holds `nowMs`: the page keeps reading it while it does. */
export function holds(period: Pick<Period, 'fromMs' | 'toMs'>, nowMs: number): boolean {
  return period.fromMs <= nowMs && nowMs < period.toMs;
}

/** Whether › may be pressed: the next period must have begun. */
export function hasNext(period: Period, nowMs: number): boolean {
  return period.kind !== 'custom' && period.toMs <= nowMs;
}

const DATE_VALUE = /^(\d{4})-(\d{2})-(\d{2})$/;

/** The earliest day a custom period may start on: the ledger is younger than this, whatever it is asked. */
export const CUSTOM_MIN_DATE = '2000-01-01';
/** The longest a custom period may be, in years; a longer one has no use and more buckets than a read may ask for. */
export const CUSTOM_MAX_YEARS = 10;

/**
 * The local midnight a `yyyy-mm-dd` value (an `<input type="date">`) names, or `null` when it is no
 * date. A year below 100 is the year it says (a field being typed passes through `0002`), never the
 * 1900s `Date` would make of it.
 */
export function dateOf(value: string): number | null {
  const match = DATE_VALUE.exec(value);
  if (match === null) return null;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const date = new Date(2000, 0, 1);
  date.setFullYear(year, month - 1, day);
  const real = date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day;
  return real ? date.getTime() : null;
}

/** The `yyyy-mm-dd` value of the local day `ms` falls on. */
export function dateValue(ms: number): string {
  const date = new Date(ms);
  const two = (n: number): string => String(n).padStart(2, '0');
  return `${String(date.getFullYear())}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
}

/** How many local days the period spans. */
export function daysIn(period: Period): number {
  return Math.round((period.toMs - period.fromMs) / DAY_MS);
}

/** Why two dates are not a period. */
export type CustomError = 'notADate' | 'tooEarly' | 'order' | 'tooLong';

export type Custom =
  | { readonly period: Period; readonly error: null }
  | { readonly period: null; readonly error: CustomError };

/**
 * The period between two whole local dates, both included, or the reason it is none: a date that is
 * missing or not a day; one before the year 2000; a start after the end; a period of more than ten
 * years. The buckets are hours for up to two days, days for up to 92, months beyond, so a period
 * never has more of them than the daemon answers (2,000).
 */
export function checkCustom(from: string, to: string): Custom {
  const start = dateOf(from);
  const last = dateOf(to);
  const min = dateOf(CUSTOM_MIN_DATE) ?? 0;
  if (start === null || last === null) return { period: null, error: 'notADate' };
  if (start < min || last < min) return { period: null, error: 'tooEarly' };
  if (start > last) return { period: null, error: 'order' };
  const end = addDays(new Date(last), 1).getTime();
  const limit = new Date(new Date(start).getFullYear() + CUSTOM_MAX_YEARS, new Date(start).getMonth(), new Date(start).getDate()).getTime();
  if (end > limit) return { period: null, error: 'tooLong' };
  const days = Math.round((end - start) / DAY_MS);
  const step: EnergyStep = days <= CUSTOM_HOURLY_DAYS ? '1h' : days <= CUSTOM_DAILY_DAYS ? '1d' : '1mo';
  return { period: { kind: 'custom', fromMs: start, toMs: end, step }, error: null };
}

/** The period between two dates, or `null` when they are none (see [`checkCustom`]). */
export function customPeriod(from: string, to: string): Period | null {
  return checkCustom(from, to).period;
}

/** The ISO week (Monday first, week 1 holds the first Thursday) of the local day `ms` falls on. */
export function isoWeek(ms: number): number {
  const date = midnight(new Date(ms));
  const thursday = addDays(date, 3 - ((date.getDay() + 6) % 7));
  const firstThursday = new Date(thursday.getFullYear(), 0, 4);
  const week1 = addDays(firstThursday, 3 - ((firstThursday.getDay() + 6) % 7));
  return 1 + Math.round((thursday.getTime() - week1.getTime()) / (7 * DAY_MS));
}

/** The words of a period: "November 2026", "Week 45 · 3 Nov – 9 Nov", "Mon, 3 Nov 2026", "2026", or the two dates. */
export function periodLabel(period: Period, i18n: I18n): string {
  const { locale, t } = i18n;
  const text = (ms: number, options: Intl.DateTimeFormatOptions): string => dateTimeFormat(locale, options).format(ms);
  const lastDay = period.toMs - 1;
  switch (period.kind) {
    case 'day':
      return text(period.fromMs, { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric' });
    case 'week': {
      const short: Intl.DateTimeFormatOptions = { day: 'numeric', month: 'short' };
      return t('energy.period.weekLabel', { week: isoWeek(period.fromMs), from: text(period.fromMs, short), to: text(lastDay, short) });
    }
    case 'month':
      return text(period.fromMs, { month: 'long', year: 'numeric' });
    case 'year':
      return text(period.fromMs, { year: 'numeric' });
    case 'custom': {
      const full: Intl.DateTimeFormatOptions = { day: 'numeric', month: 'short', year: 'numeric' };
      return `${text(period.fromMs, full)} – ${text(lastDay, full)}`;
    }
  }
}

/** The label of a bucket on the axis and in the tooltip, by the width of the buckets. */
export function bucketLabel(step: EnergyStep, ms: number, i18n: I18n): string {
  const text = (options: Intl.DateTimeFormatOptions): string => dateTimeFormat(i18n.locale, options).format(ms);
  if (step === '1h') return text({ day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  if (step === '1mo') return text({ month: 'short', year: 'numeric' });
  return text({ weekday: 'short', day: 'numeric', month: 'short' });
}

/** The start of the bucket after the one that starts at `startMs`, on the local calendar (an hour, a day or a month). */
export function nextBucket(step: EnergyStep, startMs: number): number {
  // An hour is an hour of the clock on the wall and on the epoch alike, so the hour that is repeated when
  // the clocks go back is two buckets, each with its own time (a local constructor would skip it).
  if (step === '1h') return startMs + HOUR_MS;
  const date = new Date(startMs);
  if (step === '1mo') return new Date(date.getFullYear(), date.getMonth() + 1, 1).getTime();
  return addDays(midnight(date), 1).getTime();
}

/**
 * The start of every bucket of the period, to its end: the frame the bar chart keeps, so that a
 * month that has only begun still shows thirty days, the last ones empty. The daemon answers only
 * the buckets that have begun; the others are not measured yet.
 */
export function bucketStarts(period: Period, step: EnergyStep): readonly number[] {
  const starts: number[] = [];
  for (let start = period.fromMs; start < period.toMs && starts.length < MAX_SLOTS; start = nextBucket(step, start)) starts.push(start);
  return starts;
}

/** More slots than any period holds (a century of months); a guard, not a limit anyone meets. */
const MAX_SLOTS = 2000;
