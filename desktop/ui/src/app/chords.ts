// Key chords: `G` then `H` goes to Start, `G` then `M` to Models (design-system.md "Accessibility").
// A pure state machine, so that a test can feed it keys and a clock; Shell.tsx wires it to the page.

/** How long the second key of a chord may take. */
export const CHORD_TIMEOUT_MS = 1200;

/** The second key of a chord, and where it goes. */
export const CHORDS: Readonly<Record<string, string>> = { h: '/', m: '/models' };

export interface KeyInput {
  readonly key: string;
  readonly ctrl: boolean;
  readonly meta: boolean;
  readonly alt: boolean;
  /** The key was pressed while a field, a menu or a dialog has the keys. */
  readonly captured: boolean;
  /** Milliseconds on any clock that only goes forward. */
  readonly at: number;
}

/** The first key that has been pressed, and when; or nothing. */
export type ChordState = { readonly since: number } | null;

export interface ChordStep {
  readonly state: ChordState;
  /** Where to go, once a chord is complete. */
  readonly go: string | null;
}

/** One key of input. Anything but the second key of a chord in time starts over. */
export function stepChord(state: ChordState, input: KeyInput): ChordStep {
  if (input.ctrl || input.meta || input.alt || input.captured) return { state: null, go: null };
  const key = input.key.toLowerCase();
  const waiting = state !== null && input.at - state.since <= CHORD_TIMEOUT_MS;
  if (waiting) {
    const target = CHORDS[key];
    if (target !== undefined) return { state: null, go: target };
  }
  return { state: key === 'g' ? { since: input.at } : null, go: null };
}

/** Whether a key pressed on `target` belongs to a field, a menu or a dialog rather than the page. */
export function keysAreCaptured(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  if (target.closest('input, textarea, select, [contenteditable="true"], [role="textbox"], [role="combobox"]') !== null) return true;
  return target.closest('[role="dialog"], [role="menu"], [role="listbox"]') !== null;
}
