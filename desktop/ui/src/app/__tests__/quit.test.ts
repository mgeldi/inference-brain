import { describe, expect, it } from 'vitest';

import { INITIAL_STATE, reduce } from '../store';

// The "Stopping" state keeps what the shell says about the stop: the seconds, and whether a
// model's memory is being saved. A shell that does not say is a plain stop.

describe('the quit in the store', () => {
  it('keeps whether the stop saves a memory, as the shell says it', () => {
    const saving = reduce(INITIAL_STATE, { kind: 'quit-progress', elapsedS: 4, savesState: true });
    const plain = reduce(INITIAL_STATE, { kind: 'quit-progress', elapsedS: 4, savesState: false });

    expect(saving.quit).toEqual({ elapsedS: 4, savesState: true });
    expect(plain.quit).toEqual({ elapsedS: 4, savesState: false });
  });

  it('reads a shell that does not say as a plain stop, and never as a save', () => {
    const state = reduce(INITIAL_STATE, { kind: 'quit-progress', elapsedS: 1 });

    expect(state.quit).toEqual({ elapsedS: 1, savesState: false });
  });

  it('follows the shell from second to second, also when the answer changes', () => {
    const first = reduce(INITIAL_STATE, { kind: 'quit-progress', elapsedS: 1, savesState: true });
    const second = reduce(first, { kind: 'quit-progress', elapsedS: 2, savesState: false });

    expect(second.quit).toEqual({ elapsedS: 2, savesState: false });
  });
});
