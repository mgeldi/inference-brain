import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import { createI18n } from '../../../i18n';
import {
  bucketLabel,
  bucketStarts,
  checkCustom,
  customPeriod,
  dateOf,
  dateValue,
  daysIn,
  hasNext,
  holds,
  isoWeek,
  periodLabel,
  periodOf,
  shift,
} from '../period';

// The calendar is the machine's: the tests name a zone (Berlin: summer time ends on the last Sunday
// of October and begins on the last Sunday of March) so that a day with 25 or 23 hours is the same
// on every machine that runs them.
beforeAll(() => {
  vi.stubEnv('TZ', 'Europe/Berlin');
});
afterAll(() => {
  vi.unstubAllEnvs();
});

const en = createI18n('en');
const de = createI18n('de');
const at = (year: number, month: number, day: number, hour = 12): number => new Date(year, month - 1, day, hour).getTime();

describe('the periods are whole local days', () => {
  it('a day is midnight to midnight, read by the hour', () => {
    const day = periodOf('day', at(2026, 11, 3, 15));

    expect(day).toEqual({ kind: 'day', fromMs: at(2026, 11, 3, 0), toMs: at(2026, 11, 4, 0), step: '1h' });
  });

  it('a week runs from Monday to Sunday, read by the day', () => {
    const week = periodOf('week', at(2026, 11, 5)); // a Thursday

    expect(new Date(week.fromMs).getDay()).toBe(1);
    expect(week).toMatchObject({ fromMs: at(2026, 11, 2, 0), toMs: at(2026, 11, 9, 0), step: '1d' });
    // a Sunday belongs to the week that began six days before
    expect(periodOf('week', at(2026, 11, 8)).fromMs).toBe(at(2026, 11, 2, 0));
  });

  it('a month and a year are read by the day and by the month', () => {
    expect(periodOf('month', at(2026, 2, 14))).toEqual({ kind: 'month', fromMs: at(2026, 2, 1, 0), toMs: at(2026, 3, 1, 0), step: '1d' });
    expect(periodOf('year', at(2026, 6, 1))).toEqual({ kind: 'year', fromMs: at(2026, 1, 1, 0), toMs: at(2027, 1, 1, 0), step: '1mo' });
  });

  it('a day with a change of the clock has 25 or 23 hours, and a bucket for each', () => {
    const autumn = periodOf('day', at(2026, 10, 25));
    const spring = periodOf('day', at(2026, 3, 29));

    expect(bucketStarts(autumn, '1h')).toHaveLength(25);
    expect(bucketStarts(spring, '1h')).toHaveLength(23);
    expect(daysIn(periodOf('month', at(2026, 10, 10)))).toBe(31);
  });
});

describe('stepping and the present', () => {
  it('steps by the kind: a day, a week, a month with its own length, a year', () => {
    const month = periodOf('month', at(2026, 3, 10));

    expect(shift(periodOf('day', at(2026, 3, 29)), 1).fromMs).toBe(at(2026, 3, 30, 0));
    expect(shift(periodOf('week', at(2026, 11, 5)), -1).fromMs).toBe(at(2026, 10, 26, 0));
    expect(shift(month, -1)).toMatchObject({ fromMs: at(2026, 2, 1, 0), toMs: at(2026, 3, 1, 0) });
    expect(shift(month, 1)).toMatchObject({ fromMs: at(2026, 4, 1, 0), toMs: at(2026, 5, 1, 0) });
    expect(shift(periodOf('year', at(2026, 5, 5)), -1).fromMs).toBe(at(2025, 1, 1, 0));
    expect(shift(periodOf('month', at(2026, 1, 5)), -1).fromMs).toBe(at(2025, 12, 1, 0));
  });

  it('holds now while now is inside it, and has a next only once the next one has begun', () => {
    const now = at(2026, 11, 2, 3);
    const month = periodOf('month', now);

    expect(holds(month, now)).toBe(true);
    expect(holds(shift(month, -1), now)).toBe(false);
    expect(hasNext(month, now)).toBe(false);
    expect(hasNext(shift(month, -1), now)).toBe(true);
    expect(hasNext(shift(month, 1), now)).toBe(false);
  });

  it('does not step a custom period', () => {
    const custom = customPeriod('2026-10-01', '2026-10-31');
    if (custom === null) throw new Error('a period');

    expect(shift(custom, 1)).toBe(custom);
    expect(hasNext(custom, at(2030, 1, 1))).toBe(false);
  });
});

describe('two dates make a custom period', () => {
  it('includes both days and picks the bucket by how long it is', () => {
    expect(customPeriod('2026-10-01', '2026-10-01')).toEqual({ kind: 'custom', fromMs: at(2026, 10, 1, 0), toMs: at(2026, 10, 2, 0), step: '1h' });
    expect(customPeriod('2026-10-01', '2026-10-02')?.step).toBe('1h');
    expect(customPeriod('2026-10-01', '2026-10-03')?.step).toBe('1d');
    expect(customPeriod('2026-01-01', '2026-04-02')?.step).toBe('1d'); // 92 days
    expect(customPeriod('2026-01-01', '2026-04-03')?.step).toBe('1mo'); // 93 days
    expect(customPeriod('2020-01-01', '2026-10-31')?.step).toBe('1mo');
  });

  it('is not a period when a date is missing, is not a day or comes after the other', () => {
    expect(customPeriod('', '2026-10-31')).toBeNull();
    expect(customPeriod('2026-10-31', '2026-10-01')).toBeNull();
    expect(customPeriod('2026-02-30', '2026-03-01')).toBeNull();
    expect(customPeriod('31.10.2026', '2026-11-01')).toBeNull();
  });

  it('says why two dates are not a period: not a date, before 2000, reversed, more than ten years', () => {
    expect(checkCustom('', '2026-10-31').error).toBe('notADate');
    expect(checkCustom('2026-10-01', '2026-02-30').error).toBe('notADate');
    expect(checkCustom('1999-12-31', '2026-10-31').error).toBe('tooEarly');
    expect(checkCustom('2000-01-01', '2000-01-02')).toMatchObject({ error: null });
    expect(checkCustom('2026-10-31', '2026-10-01').error).toBe('order');
    expect(checkCustom('2016-10-01', '2026-09-30').error).toBeNull();
    expect(checkCustom('2016-10-01', '2026-10-01').error).toBe('tooLong');
    expect(checkCustom('2000-01-01', '2026-10-31').error).toBe('tooLong');
  });

  it('passes through the years of a field being typed without a wrong reason: 0002 is the year 2, before 2000', () => {
    for (const year of ['0002', '0020', '0202', '1835']) {
      expect(dateOf(`${year}-11-01`), year).not.toBeNull();
      expect(checkCustom(`${year}-11-01`, '2026-11-01').error, year).toBe('tooEarly');
    }
    expect(new Date(dateOf('0002-11-01') ?? 0).getFullYear()).toBe(2);
  });

  it('keeps the buckets of every period it allows under what the daemon answers', () => {
    const longest = checkCustom('2016-11-02', '2026-11-01').period;
    if (longest === null) throw new Error('a period');
    expect(longest.step).toBe('1mo');
    expect(bucketStarts(longest, longest.step).length).toBeLessThanOrEqual(121);
    expect(bucketStarts(periodOf('year', at(2026, 6, 1)), '1mo')).toHaveLength(12);
  });

  it('reads and writes the value of a date field', () => {
    expect(dateOf('2026-10-31')).toBe(at(2026, 10, 31, 0));
    expect(dateOf('2026-13-01')).toBeNull();
    expect(dateValue(at(2026, 3, 9, 23))).toBe('2026-03-09');
  });
});

describe('the words of a period', () => {
  it('counts ISO weeks: Monday first, the week of the first Thursday is the first', () => {
    expect(isoWeek(at(2026, 11, 2))).toBe(45);
    expect(isoWeek(at(2026, 1, 1))).toBe(1);
    expect(isoWeek(at(2027, 1, 1))).toBe(53);
    expect(isoWeek(at(2026, 12, 28))).toBe(53);
  });

  it('is the month and year, the week with its days, the day, the year, or the two dates', () => {
    expect(periodLabel(periodOf('month', at(2026, 11, 2)), en)).toBe('November 2026');
    expect(periodLabel(periodOf('month', at(2026, 11, 2)), de)).toBe('November 2026');
    expect(periodLabel(periodOf('week', at(2026, 11, 5)), en)).toBe('Week 45 · Nov 2 – Nov 8');
    expect(periodLabel(periodOf('week', at(2026, 11, 5)), de)).toBe('KW 45 · 2. Nov. – 8. Nov.');
    expect(periodLabel(periodOf('year', at(2026, 11, 2)), en)).toBe('2026');
    expect(periodLabel(periodOf('day', at(2026, 11, 3)), en)).toBe('Tue, Nov 3, 2026');
    const custom = customPeriod('2026-10-01', '2026-10-31');
    if (custom === null) throw new Error('a period');
    expect(periodLabel(custom, en)).toBe('Oct 1, 2026 – Oct 31, 2026');
  });

  it('labels a bucket by its width', () => {
    expect(bucketLabel('1h', at(2026, 11, 3, 14), en)).toBe('Nov 3, 14:00');
    expect(bucketLabel('1d', at(2026, 11, 3, 0), en)).toBe('Tue, Nov 3');
    expect(bucketLabel('1mo', at(2026, 11, 1, 0), en)).toBe('Nov 2026');
  });

  it('has a frame of buckets from the start to the end of the period, whatever has begun', () => {
    expect(bucketStarts(periodOf('month', at(2026, 11, 2)), '1d')).toHaveLength(30);
    expect(bucketStarts(periodOf('year', at(2026, 11, 2)), '1mo')).toHaveLength(12);
    expect(bucketStarts(periodOf('week', at(2026, 11, 2)), '1d')).toHaveLength(7);
  });
});
