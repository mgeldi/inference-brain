// A trailing debounce with a flush, over timers that a test can replace. The slider moves many
// times a second and a preview is a call into the library; the page asks for one when the thumb has
// rested a moment, and at once when the pointer lets go.

/** The rest the thumb takes before a preview is asked for, in milliseconds. */
export const PREVIEW_DEBOUNCE_MS = 150;

export interface Timers {
  readonly set: (work: () => void, milliseconds: number) => number;
  readonly clear: (handle: number) => void;
}

export interface Debounced<T> {
  /** Asks for `value` after the rest; a later ask replaces it. */
  readonly ask: (value: T) => void;
  /** Runs the waiting ask now, if there is one. */
  readonly flush: () => void;
  /** Drops the waiting ask. */
  readonly cancel: () => void;
}

export function debounced<T>(run: (value: T) => void, milliseconds: number, timers: Timers): Debounced<T> {
  let handle: number | null = null;
  let waiting: { readonly value: T } | null = null;
  const cancel = (): void => {
    if (handle !== null) timers.clear(handle);
    handle = null;
    waiting = null;
  };
  const flush = (): void => {
    const pending = waiting;
    cancel();
    if (pending !== null) run(pending.value);
  };
  const ask = (value: T): void => {
    if (handle !== null) timers.clear(handle);
    waiting = { value };
    handle = timers.set(flush, milliseconds);
  };
  return { ask, flush, cancel };
}

/** The browser's timers. */
export const BROWSER_TIMERS: Timers = {
  set: (work, milliseconds) => window.setTimeout(work, milliseconds),
  clear: (handle) => {
    window.clearTimeout(handle);
  },
};
