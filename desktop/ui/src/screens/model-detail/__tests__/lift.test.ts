import { describe, expect, it } from 'vitest';

import type { ArgvDiff } from '../../../api/preview';
import { showsLiftDialog } from '../lift';

// F6: the dialog "The arguments of this model change once" was seen with "Before: no arguments /
// After: no arguments". The producer `argv_diff` (src/desktop/preview.rs) answers whenever a typed
// edit writes into the profile, and the row's arguments can come back equal — so the page asks the
// one question that matters: do the raw arguments really change? (F5: the head's "Save and start"
// asks the same question the bar asks, through this function.)/** The preview's answer of an edit that lifted `lifted` out of `from` and left `to`. */
function diff(from: string[], to: string[], lifted: string[] = []): ArgvDiff {
  return { from, to, lifted };
}

describe('showsLiftDialog', () => {
  it('says nothing when the preview names no change at all', () => {
    expect(showsLiftDialog(null)).toBe(false);
  });

  it('says nothing when both sides have no argument: the empty dialog that must not open', () => {
    expect(showsLiftDialog(diff([], []))).toBe(false);
    // The shape that was seen: a typed setting took a raw argument over, and the lists stayed equal.
    expect(showsLiftDialog(diff([], [], ['-ctk q8_0']))).toBe(false);
  });

  it('says nothing when the same arguments stand in a different order', () => {
    expect(showsLiftDialog(diff(['--temp', '0.7', '-c', '4096'], ['-c', '4096', '--temp', '0.7']))).toBe(false);
  });

  it('shows the dialog when an argument leaves the row', () => {
    expect(showsLiftDialog(diff(['-ctk', 'q8_0'], []))).toBe(true);
  });

  it('shows the dialog when an argument comes to the row, or one is replaced by another', () => {
    expect(showsLiftDialog(diff([], ['-ctk', 'q8_0']))).toBe(true);
    expect(showsLiftDialog(diff(['-ctk', 'q8_0'], ['-ctk', 'q4_0']))).toBe(true);
    expect(showsLiftDialog(diff(['--n-cpu-moe', '4'], ['--n-cpu-moe', '8']))).toBe(true);
  });

  it('keeps a repeated argument: the count of a token is part of the list', () => {
    expect(showsLiftDialog(diff(['-ctk', 'q8_0', '-ctk', 'q4_0'], ['-ctk', 'q8_0']))).toBe(true);
    expect(showsLiftDialog(diff(['--lora', 'a.gguf', '--lora', 'b.gguf'], ['--lora', 'b.gguf', '--lora', 'a.gguf']))).toBe(false);
  });
});
