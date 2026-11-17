import { describe, expect, it } from 'vitest';

import { ANSWERED, STEPPING, sameAnswering, sameSettled, type Answering, type Settled } from '../settled';
import { sameData } from '../stable';

// The sections of the model page that a step of the memory slider does not touch are not drawn for
// one (`settled.ts`): they are drawn again when a field of the page that a step leaves where it was
// changes, or when a prop of their own does. What the step moves is a short, named list. The answer of
// the library, which come after the last step, move a second short list: the sections that do not
// show their figures are not drawn for them either, and the ones that do (the rail) are drawn for
// the figures they show and not for a step.

/** The page's state as far as these tests read it: a few fields, the stepping ones among them. */
function pageOf(fields: Readonly<Record<string, unknown>>): { readonly detail: Settled } {
  return { detail: fields as unknown as Settled };
}

function answeringOf(fields: Readonly<Record<string, unknown>>): { readonly detail: Answering<'rail' | 'pending'> } {
  return { detail: fields as unknown as Answering<'rail' | 'pending'> };
}

describe('the sections a step of the slider does not draw', () => {
  const still = { row: { key: 'aster' }, shown: { id: 1 }, apply: { busy: false }, setPreset: () => undefined };

  it('are not drawn again when only the memory and what is worked out from it moved', () => {
    const before = pageOf({ ...still, staged: { context: 131072 }, edits: [{ field: 'context_per_slot', value: '131072' }], unset: [], exact: { text: '131072' }, contextIndex: 5, memoryNote: null });
    const after = pageOf({ ...still, staged: { context: 65536 }, edits: [{ field: 'context_per_slot', value: '65536' }], unset: [], exact: { text: '65536' }, contextIndex: 4, memoryNote: { kind: 'beyond', tokens: 1 } });

    expect(sameSettled(before, after)).toBe(true);
  });

  it('are drawn again when any other field of the page changed, a row that was edited or a request that went out', () => {
    const before = pageOf({ ...still, staged: { context: 131072 } });

    expect(sameSettled(before, pageOf({ ...still, identity: { name: 'b' }, staged: { context: 131072 } }))).toBe(false);
    expect(sameSettled(before, pageOf({ ...still, apply: { busy: false }, staged: { context: 131072 } }))).toBe(false);
    expect(sameSettled(before, pageOf({ ...still, setPreset: () => undefined, staged: { context: 131072 } }))).toBe(false);
    expect(sameSettled(before, pageOf({ ...still, staged: { context: 131072 }, baseline: { id: 2 } }))).toBe(false);
  });

  it('are not drawn again for the answers of the library: the preview that came, the rail worked out from it, the words that say it was asked for, the prices', () => {
    const before = pageOf({ ...still, staged: { context: 131072 }, shown: { id: 1 }, rail: { used: 1 }, ramBase: { own: false }, pending: true, error: null, followers: [], extended: false, memoryFix: null, costs: { known: false } });
    const answered = pageOf({ ...still, staged: { context: 131072 }, shown: { id: 2 }, rail: { used: 2 }, ramBase: { own: true }, pending: false, error: '', followers: [{ id: 1 }], extended: true, memoryFix: 65536, costs: { known: true } });

    expect(sameSettled(before, answered)).toBe(true);
  });

  it('that show the answer are drawn again for the figures they show, and not for a step or for another answer', () => {
    const same = sameAnswering(['rail', 'pending']);
    const rail = { used: 1 };
    const before = answeringOf({ ...still, staged: { context: 131072 }, rail, pending: true, costs: { known: false }, memoryFix: null });

    // a step moves the memory staged
    expect(same(before, answeringOf({ ...still, staged: { context: 65536 }, rail, pending: true, costs: { known: false }, memoryFix: null }))).toBe(true);
    // the answer moves the rail and what says it was asked for
    expect(same(before, answeringOf({ ...still, staged: { context: 131072 }, rail: { used: 2 }, pending: false, costs: { known: false }, memoryFix: null }))).toBe(false);
    expect(same(before, answeringOf({ ...still, staged: { context: 131072 }, rail, pending: false, costs: { known: false }, memoryFix: null }))).toBe(false);
    // the prices and the memory that fits are other answers: a section that does not show them is not drawn for them
    expect(same(before, answeringOf({ ...still, staged: { context: 131072 }, rail, pending: true, costs: { known: true }, memoryFix: 65536 }))).toBe(true);
    // anything the page settled is read as before
    expect(same(before, answeringOf({ ...still, apply: { busy: false }, staged: { context: 131072 }, rail, pending: true, costs: { known: false }, memoryFix: null }))).toBe(false);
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

  it('name the fields the answer of the estimate moves, and the rail and the preview in view are among them', () => {
    expect(ANSWERED).toContain('shown');
    expect(ANSWERED).toContain('rail');
    expect(ANSWERED).toContain('pending');
    expect(ANSWERED).toContain('costs');
    // a step moves none of them by itself: the two lists do not overlap
    for (const name of ANSWERED) expect(STEPPING).not.toContain(name);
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
