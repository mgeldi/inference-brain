// Times of day as the Activity screen writes them: "13:12" for today, "yesterday 21:40" for the day
// before and "Oct 29 21:40" beyond. The day is the calendar day of the machine, not 24 hours back.
import { NBSP, type I18n } from '../../i18n';
import { dateTimeFormat } from '../../lib/intl';
import { SPACE } from '../../lib/symbols';

const DAY_MS = 24 * 60 * 60_000;

/** Midnight (local time) of the day `ms` falls on. */
export function startOfDay(ms: number): number {
  return new Date(ms).setHours(0, 0, 0, 0);
}

/** How many calendar days `ms` lies before `nowMs`: 0 today, 1 yesterday. Never negative. */
export function daysBefore(ms: number, nowMs: number): number {
  return Math.max(0, Math.round((startOfDay(nowMs) - startOfDay(ms)) / DAY_MS));
}

/** The time of `ms` with its day when it is not today. */
export function whenOf(i18n: I18n, ms: number, nowMs: number): string {
  const clock = i18n.format.clock(ms);
  const days = daysBefore(ms, nowMs);
  if (days === 0) return clock;
  if (days === 1) return `${i18n.t('activity.when.yesterday')}${SPACE}${clock}`;
  const date = dateTimeFormat(i18n.locale, { day: 'numeric', month: 'short' }).format(ms);
  return `${date}${SPACE}${clock}`;
}

/** A span as `13:12–13:22` (the end carries no day when it is the same day as the start). */
export function spanOf(i18n: I18n, fromMs: number, toMs: number, nowMs: number): string {
  const start = whenOf(i18n, fromMs, nowMs);
  const sameDay = daysBefore(fromMs, nowMs) === daysBefore(toMs, nowMs);
  const end = sameDay ? i18n.format.clock(toMs) : whenOf(i18n, toMs, nowMs);
  return `${start}–${end}`;
}

/** `14:31:07`: the time of day to the second, for the log and for a chart of minutes. */
export function clockSeconds(i18n: I18n, ms: number): string {
  return dateTimeFormat(i18n.locale, { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' }).format(ms);
}

/** The time of a chart sample: to the second for minutes and an hour, with its day for a persisted day. */
export function stamp(i18n: I18n, ms: number, nowMs: number, days: boolean): string {
  return days ? whenOf(i18n, ms, nowMs) : clockSeconds(i18n, ms);
}

/** A short span the way a person says it: `1.9 s` under ten seconds (a restore), `2 min 14 s` beyond. */
export function shortSpan(i18n: I18n, ms: number): string {
  if (ms >= 10_000) return i18n.format.duration(ms);
  return `${i18n.format.number(ms / 1000, 1)}${NBSP}${i18n.t('unit.second')}`;
}
