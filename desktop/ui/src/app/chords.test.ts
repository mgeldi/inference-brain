import { describe, expect, it } from 'vitest';

import { CHORD_TIMEOUT_MS, stepChord, type ChordState, type KeyInput } from './chords';

const key = (name: string, at: number, extra: Partial<KeyInput> = {}): KeyInput => ({
  key: name,
  ctrl: false,
  meta: false,
  alt: false,
  captured: false,
  at,
  ...extra,
});

/** Types the keys one after the other, 100 ms apart, and returns where the last one led. */
function type(keys: readonly (string | KeyInput)[], start = 0): string | null {
  let state: ChordState = null;
  let go: string | null = null;
  keys.forEach((entry, index) => {
    const step = stepChord(state, typeof entry === 'string' ? key(entry, start + index * 100) : entry);
    state = step.state;
    go = step.go;
  });
  return go;
}

describe('g_h_g_m_chords', () => {
  it('goes to Start on G then H and to Models on G then M', () => {
    expect(type(['g', 'h'])).toBe('/');
    expect(type(['g', 'm'])).toBe('/models');
  });

  it('does not mind the case of the keys', () => {
    expect(type(['G', 'H'])).toBe('/');
    expect(type(['g', 'M'])).toBe('/models');
  });

  it('needs the second key within the timeout', () => {
    expect(type([key('g', 0), key('h', CHORD_TIMEOUT_MS)])).toBe('/');
    expect(type([key('g', 0), key('h', CHORD_TIMEOUT_MS + 1)])).toBeNull();
  });

  it('starts over on any other key, and a second G starts a new chord', () => {
    expect(type(['g', 'x', 'h'])).toBeNull();
    expect(type(['g', 'g', 'm'])).toBe('/models');
  });

  it('does nothing for H or M alone', () => {
    expect(type(['h'])).toBeNull();
    expect(type(['m'])).toBeNull();
  });

  it('ignores a key with Ctrl, Meta or Alt held, which belongs to the system or to the app', () => {
    expect(type([key('g', 0), key('h', 100, { ctrl: true })])).toBeNull();
    expect(type([key('g', 0, { meta: true }), key('h', 100)])).toBeNull();
    expect(type([key('g', 0), key('h', 100, { alt: true })])).toBeNull();
  });

  it('ignores keys typed into a field, a menu or a dialog', () => {
    expect(type([key('g', 0, { captured: true }), key('h', 100, { captured: true })])).toBeNull();
    expect(type([key('g', 0), key('h', 100, { captured: true })])).toBeNull();
  });
});
