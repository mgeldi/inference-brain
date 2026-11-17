import { describe, expect, it } from 'vitest';

import { nextMidnight, nextMoment } from '../clock';
import { hasNext, holds, periodOf } from '../period';

// The Energy page asks for a render at the moments what it says of "now" changes (`clock.ts`): the
// end of the period it shows, where "Next" turns on and "Today" turns off, and midnight, where the
// last date a custom range may name moves on. These are the moments, over the calendar of the
// machine the test runs on.

const at = (year: number, month: number, day: number, hour = 0, minute = 0, second = 0): number =>
  new Date(year, month - 1, day, hour, minute, second).getTime();

describe('the moments the Energy page renders at', () => {
  it('is the first moment after now, and none when every moment is past', () => {
    expect(nextMoment(10, [5, 30, 20, 10])).toBe(20);
    expect(nextMoment(10, [5, 10])).toBeNull();
    expect(nextMoment(10, [])).toBeNull();
  });

  it('is the next local midnight, from the middle of the day and from the last second of it', () => {
    expect(nextMidnight(at(2026, 11, 17, 12, 30))).toBe(at(2026, 11, 18));
    expect(nextMidnight(at(2026, 11, 17, 23, 59, 59))).toBe(at(2026, 11, 18));
    expect(nextMidnight(at(2026, 11, 17))).toBe(at(2026, 11, 18));
    expect(nextMidnight(at(2026, 12, 31, 8))).toBe(at(2027, 1, 1));
  });

  it('turns "Next" on and "Today" off at the end of the day the page shows, which is the moment it asks for', () => {
    const now = at(2026, 11, 17, 23, 59, 30);
    const day = periodOf('day', now);
    const moment = nextMoment(now, [day.fromMs, day.toMs, nextMidnight(now)]);

    expect(moment).toBe(day.toMs);
    expect(holds(day, now)).toBe(true);
    expect(hasNext(day, now)).toBe(false);
    expect(holds(day, (moment ?? 0) + 25)).toBe(false);
    expect(hasNext(day, (moment ?? 0) + 25)).toBe(true);
  });

  it('asks for the end of the month, which is also a midnight, only once', () => {
    const now = at(2026, 11, 30, 23, 0);
    const month = periodOf('month', now);

    expect(nextMoment(now, [month.fromMs, month.toMs, nextMidnight(now)])).toBe(at(2026, 12, 1));
    expect(month.toMs).toBe(at(2026, 12, 1));
  });

  it('asks for the midnight when the period shown is far from now (a year, a past week)', () => {
    const now = at(2026, 11, 17, 9);
    const year = periodOf('year', now);
    expect(nextMoment(now, [year.fromMs, year.toMs, nextMidnight(now)])).toBe(at(2026, 11, 18));
    const past = periodOf('week', at(2026, 10, 5));
    expect(nextMoment(now, [past.fromMs, past.toMs, nextMidnight(now)])).toBe(at(2026, 11, 18));
  });
});
