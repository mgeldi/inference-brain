import { describe, expect, it } from 'vitest';

import type { ProfilePreview } from '../../../../api/preview';
import { depthActs } from '../profile';

/** A preview that declares the named fields, with the values given (`null`: declared, not stated). */
function declaring(fields: Readonly<Record<string, string | null>>): ProfilePreview {
  const knobs = Object.entries(fields).map(([name, value]) => ({ name, value }));
  return { knobs } as unknown as ProfilePreview;
}

describe('the draft tokens per step (WIN-247)', () => {
  it('act only in a method that drafts on an engine with methods to choose', () => {
    const llama = declaring({ 'speculative.mode': null, 'speculative.depth': null });
    expect(depthActs(llama, 'mtp', true)).toBe(true);
    expect(depthActs(llama, 'draft', null)).toBe(true);
    expect(depthActs(llama, 'off', true)).toBe(false);
    expect(depthActs(llama, 'ngram', true)).toBe(false);
  });

  it('are left out for a PolyStrata file with no head and no draft model', () => {
    const poly = declaring({ 'speculative.depth': null, 'speculative.model': null });
    expect(depthActs(poly, 'off', false)).toBe(false);
    expect(depthActs(poly, 'off', true)).toBe(true);
    expect(depthActs(poly, 'off', null)).toBe(true);
    expect(depthActs(declaring({ 'speculative.depth': null, 'speculative.model': 'draft.gguf' }), 'off', false)).toBe(true);
    // A depth the launch states stays visible, so it can be read and changed.
    expect(depthActs(declaring({ 'speculative.depth': '4', 'speculative.model': null }), 'off', false)).toBe(true);
  });

  it('stay for an engine that looks ahead by prompt lookup without a head (Strata)', () => {
    expect(depthActs(declaring({ 'speculative.depth': null }), 'off', false)).toBe(true);
  });
});
