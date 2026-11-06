import { describe, expect, it } from 'vitest';

import { canChoose, compact, hasNotReady, matches, narrowed, pageIndex, roomRows, rowsOf, searchTextOf, searchWords, startIndex, stepIndex, viewOf, type PickerOption } from './pickerList';

// The list logic of the model picker on small synthetic rows: what a search keeps, which rows come
// first, which rows the keys land on.

function option(key: string, patch: Partial<PickerOption> = {}): PickerOption {
  const facts = patch.facts ?? ['Q4_K_M', '128K', 'Llama'];
  return {
    key,
    name: key.toUpperCase(),
    facts,
    glyph: 'stopped',
    mark: null,
    ready: true,
    running: false,
    locked: false,
    search: searchTextOf([key, ...facts]),
    ...patch,
  };
}

const NOT_READY = { ready: false, glyph: 'none', mark: { text: 'File missing', tone: 'quiet' } } as const;
const LOCKED = { ...NOT_READY, locked: true } as const;

describe('a search', () => {
  it('splits on blanks, folds case and keeps nothing out when it is empty', () => {
    expect(searchWords('  Q4  K_M ')).toEqual(['q4', 'k_m']);
    expect(searchWords('   ')).toEqual([]);
    const rows = [option('a'), option('b')];
    expect(narrowed(rows, '  ')).toBe(rows);
  });

  it('reads the name, the quant, the context and the engine', () => {
    const rows = [
      option('aster', { facts: ['Q4_K_XL', '256K', 'llama.cpp'] }),
      option('borealis', { facts: ['AWQ 4-bit', '128K', 'vLLM'] }),
      option('cinder', { facts: ['IQ2_S', '64K', 'PolyStrata'] }),
    ];
    const keys = (query: string): string[] => narrowed(rows, query).map((row) => row.key);
    expect(keys('aster')).toEqual(['aster']);
    expect(keys('awq')).toEqual(['borealis']);
    expect(keys('vllm')).toEqual(['borealis']);
    expect(keys('256k')).toEqual(['aster']);
    expect(keys('64K')).toEqual(['cinder']);
    expect(keys('poly')).toEqual(['cinder']);
    expect(keys('llama q4')).toEqual(['aster']);
    expect(keys('nothing like this')).toEqual([]);
  });

  it('reads Q4_K_M and q4km the same, in both directions', () => {
    const row = option('x', { facts: ['Q4_K_M', '128K', 'llama.cpp'] });
    expect(compact('Q4_K_M')).toBe('q4km');
    expect(matches(row, searchWords('q4km'))).toBe(true);
    expect(matches(row, searchWords('q4_k_m'))).toBe(true);
    expect(matches(row, searchWords('q4 k m'))).toBe(true);
    expect(matches(row, searchWords('q5'))).toBe(false);
    // A word of punctuation only (a dash on its way to a name) does not empty the list.
    expect(matches(row, searchWords('---'))).toBe(true);
  });
});

describe('the view of the list', () => {
  const rows = [
    option('a'),
    option('b', NOT_READY),
    option('c', { running: true, glyph: 'ready', mark: { text: 'Loaded', tone: 'good' } }),
    option('d'),
    option('e', NOT_READY),
  ];

  it('puts the rows that can start first, the loaded row at the top, and the others behind', () => {
    const view = viewOf(rows, '', '');
    expect(view.held).toBeNull();
    expect(view.ready.map((row) => row.key)).toEqual(['c', 'a', 'd']);
    expect(view.notReady.map((row) => row.key)).toEqual(['b', 'e']);
  });

  it('counts only what the search keeps among the rows that cannot start', () => {
    expect(viewOf(rows, 'e', '').notReady.map((row) => row.key)).toEqual(['e']);
    expect(viewOf(rows, 'zzz', '')).toEqual({ held: null, ready: [], notReady: [] });
  });

  it('keeps the row that is chosen visible when it cannot start, apart from both groups, and leads with it', () => {
    const view = viewOf(rows, '', 'e');
    expect(view.held?.key).toBe('e');
    expect(view.ready.map((row) => row.key)).toEqual(['c', 'a', 'd']);
    expect(view.notReady.map((row) => row.key)).toEqual(['b']);
    expect(rowsOf(view, false).map((row) => row.key)).toEqual(['e', 'c', 'a', 'd']);
    expect(rowsOf(view, true).map((row) => row.key)).toEqual(['e', 'c', 'a', 'd', 'b']);
    // A search that does not keep it drops it.
    expect(viewOf(rows, 'c', 'e').held).toBeNull();
    expect(viewOf(rows, 'c', 'e').ready.map((row) => row.key)).toEqual(['c']);
    // A chosen row that can start is in the first group like any other.
    expect(viewOf(rows, '', 'a').held).toBeNull();
  });
});

describe('the keys', () => {
  const rows = [option('a'), option('b', LOCKED), option('c'), option('d', LOCKED), option('e')];

  it('says which rows can be chosen: a row that is shown dimmed cannot, a row behind the toggle that is not locked can', () => {
    expect(rows.map(canChoose)).toEqual([true, false, true, false, true]);
    expect(canChoose(option('f', NOT_READY))).toBe(true);
  });

  it('moves over the rows that can be chosen and wraps at both ends', () => {
    expect(stepIndex(rows, 0, 1)).toBe(2);
    expect(stepIndex(rows, 4, 1)).toBe(0);
    expect(stepIndex(rows, 0, -1)).toBe(4);
    expect(stepIndex(rows, -1, 1)).toBe(0);
    expect(stepIndex(rows, rows.length, -1)).toBe(4);
  });

  it('stops at the ends where it is asked not to wrap, and a page key lands on the last row that can be chosen', () => {
    expect(stepIndex(rows, 4, 1, false)).toBeNull();
    expect(stepIndex(rows, 0, -1, false)).toBeNull();
    expect(pageIndex(rows, 0, 1, 8)).toBe(4);
    expect(pageIndex(rows, 4, -1, 8)).toBe(0);
    expect(pageIndex(rows, 0, 1, 1)).toBe(2);
    expect(pageIndex(rows, 4, 1, 8)).toBe(4);
  });

  it('has nowhere to go when no row can be chosen', () => {
    expect(stepIndex([option('b', LOCKED)], -1, 1)).toBeNull();
    expect(stepIndex([], -1, 1)).toBeNull();
  });

  it('starts on the chosen row if it is listed and can be chosen, else on the first that can', () => {
    expect(startIndex(rows, 'c')).toBe(2);
    expect(startIndex(rows, 'b')).toBe(0);
    expect(startIndex(rows, '')).toBe(0);
    expect(startIndex([], '')).toBeNull();
  });
});

describe('the room of the panel', () => {
  const rows = [option('a'), option('b', NOT_READY), option('c'), option('d', LOCKED), option('e')];

  it('is what the list holds with no search, so that a search does not make the panel smaller', () => {
    expect(roomRows(rows, '', false)).toBe(3);
    // The toggle adds the rows behind it.
    expect(roomRows(rows, '', true)).toBe(5);
    // A chosen row that cannot start leads the list and counts.
    expect(roomRows(rows, 'b', false)).toBe(4);
    expect(roomRows([], '', true)).toBe(0);
  });

  it('keeps the toggle while any row of the catalog is behind it', () => {
    expect(hasNotReady(rows, '')).toBe(true);
    expect(hasNotReady([option('a'), option('c')], '')).toBe(false);
    // A chosen row that cannot start is on the list, not behind the toggle.
    expect(hasNotReady([option('a'), option('b', NOT_READY)], 'b')).toBe(false);
  });
});
