// The moments at which what the Energy page says of "now" changes, and the render that is made at
// each. The page worked "now" out at every render, and a dashboard tick used to be one every second;
// now that a tick renders only what reads what moved, nothing renders the page at the end of a
// period, where "Next" turns on and "Today" turns off, or at midnight, where the last day a custom
// range may name moves on. So the page asks for a render at the next of those moments.
import { useEffect, useState } from 'react';

/** The longest a timer is set for: a delay past 2^31 - 1 ms fires at once. */
const LONGEST_MS = 2_147_483_647;
/** A moment is rendered this long after it, so that the clock the render reads is past it. */
const PAST_MS = 25;

/** The first of `moments` that is after `nowMs`; `null` when none is. */
export function nextMoment(nowMs: number, moments: readonly number[]): number | null {
  const later = moments.filter((moment) => moment > nowMs);
  return later.length === 0 ? null : Math.min(...later);
}

/** The next local midnight after `nowMs`, where the date `dateValue` writes moves on. */
export function nextMidnight(nowMs: number): number {
  const now = new Date(nowMs);
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime();
}

/**
 * Renders the caller again just after the next of `moments` (and after each one that follows it).
 * The caller reads `Date.now()` as it renders, which is how it knows the moment has passed.
 */
export function useRenderAfter(moments: readonly number[]): void {
  const [, setRenders] = useState(0);
  const next = nextMoment(Date.now(), moments);
  useEffect(() => {
    if (next === null) return undefined;
    const wait = Math.min(Math.max(next - Date.now(), 0) + PAST_MS, LONGEST_MS);
    const timer = setTimeout(() => {
      setRenders((count) => count + 1);
    }, wait);
    return () => {
      clearTimeout(timer);
    };
  }, [next]);
}
