import { describe, expect, it } from 'vitest';

import { STEPPING, sameSettled, type Settled } from '../settled';
import { sameData } from '../stable';

// The sections of the model page that a step of the memory slider does not touch are not drawn for
// one (`settled.ts`): they are drawn again when a field of the page that a step leaves where it was
// changes, or when a prop of their own does. What the step moves is a short, named list.

/** The page's state as far as these tests read it: a few fields, the stepping ones among them. */
function pageOf(fields: Readonly<Record<string, unknown>>): { readonly detail: Settled } {
  return { detail: fields as unknown as Settled };
}

describe('the sections a step of the slider does not draw', () => {
  const still = { row: { key: 'aster' }, shown: { id: 1 }, apply: { busy: false }, setPreset: () => undefined };

  it('are not drawn again when only the memory and what is worked out from it moved', () => {
    const before = pageOf({ ...still, staged: { context: 131072 }, edits: [{ field: 'context_per_slot', value: '131072' }], unset: [], exact: { text: '131072' }, contextIndex: 5, memoryNote: null });
    const after = pageOf({ ...still, staged: { context: 65536 }, edits: [{ field: 'context_per_slot', value: '65536' }], unset: [], exact: { text: '65536' }, contextIndex: 4, memoryNote: { kind: 'beyond', tokens: 1 } });

    expect(sameSettled(before, after)).toBe(true);
  });

  it('are drawn again when any other field of the page changed, a preview that came or a request that went out', () => {
    const before = pageOf({ ...still, staged: { context: 131072 } });

    expect(sameSettled(before, pageOf({ ...still, shown: { id: 2 }, staged: { context: 131072 } }))).toBe(false);
    expect(sameSettled(before, pageOf({ ...still, apply: { busy: false }, staged: { context: 131072 } }))).toBe(false);
    expect(sameSettled(before, pageOf({ ...still, setPreset: () => undefined, staged: { context: 131072 } }))).toBe(false);
    expect(sameSettled(before, pageOf({ ...still, staged: { context: 131072 }, pending: true }))).toBe(false);
  });

  it('are drawn again when a prop of their own changed', () => {
    const { detail } = pageOf(still);
    const start = { pending: false };
    const props = { detail, start };
    const again = { detail, start };
    const moved = { detail, start: { pending: false } };
    const named = { detail, start, model: 'aster' };

    expect(sameSettled(props, again)).toBe(true);
    expect(sameSettled(props, moved)).toBe(false);
    expect(sameSettled(props, named)).toBe(false);
  });

  it('name the fields a step moves, and the memory staged is among them', () => {
    expect(STEPPING).toContain('staged');
    expect(STEPPING).toContain('edits');
    expect(STEPPING).toContain('exact');
  });
});

describe('plain data that says the same is one thing', () => {
  it('compares numbers, text, lists and objects by what they say', () => {
    expect(sameData([4096, 8192], [4096, 8192])).toBe(true);
    expect(sameData({ kind: 'known', value: 'short' }, { kind: 'known', value: 'short' })).toBe(true);
    expect(sameData({ kind: 'known', value: 'short' }, { kind: 'known', value: 'long' })).toBe(false);
    expect(sameData([4096], [4096, 8192])).toBe(false);
    expect(sameData({ a: 1 }, { a: 1, b: undefined })).toBe(false);
    expect(sameData(null, {})).toBe(false);
    expect(sameData(null, null)).toBe(true);
    expect(sameData([], {})).toBe(false);
  });
});
