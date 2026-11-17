// Values and functions that keep their identity from one render of the model page to the next, so
// that a section that is handed them is not drawn again for a step of the memory slider that did not
// change what it shows (`settled.ts`). A step renders the page's hook once; what the hook hands out
// must be the same object when it is the same content, and the same function when it does the same.
import { useCallback, useRef } from 'react';

/** Whether two plain values (numbers, strings, booleans, `null`, arrays and objects of them) say the same. */
export function sameData(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  if (Array.isArray(a) || Array.isArray(b)) {
    return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((item, index) => sameData(item, b[index]));
  }
  const left = Object.entries(a);
  const right = new Map(Object.entries(b));
  return left.length === right.size && left.every(([name, value]) => right.has(name) && sameData(value, right.get(name)));
}

/** `value`, or the one the last render had when it says the same: a section that reads it does not see a change. */
export function useKept<T>(value: T): T {
  const kept = useRef(value);
  if (kept.current !== value && sameData(kept.current, value)) return kept.current;
  kept.current = value;
  return value;
}

/** A function that is the same for the whole life of the page and calls the latest `work`. */
export function useStable<Args extends readonly unknown[], Result>(work: (...args: Args) => Result): (...args: Args) => Result {
  const latest = useRef(work);
  latest.current = work;
  return useCallback((...args: Args) => latest.current(...args), []);
}
