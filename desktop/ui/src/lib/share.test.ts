import { describe, expect, it } from 'vitest';

import { shared } from './share';

/** A tree that is deep-frozen: a write to it throws, so a test of "inputs untouched" cannot miss one. */
function frozen<T>(value: T): T {
  if (typeof value === 'object' && value !== null) {
    for (const inner of Object.values(value)) frozen(inner);
    Object.freeze(value);
  }
  return value;
}

const copy = <T>(value: T): T => structuredClone(value);

interface Row {
  readonly key: string;
  readonly name: string;
  readonly fit: { readonly verdict: string; readonly mib: number } | null;
}

const rows = (): Row[] => [
  { key: 'aster', name: 'Aster', fit: { verdict: 'fits', mib: 20_000 } },
  { key: 'birch', name: 'Birch', fit: { verdict: 'tight', mib: 31_000 } },
  { key: 'cedar', name: 'Cedar', fit: null },
];

describe('shared answers the previous object for whatever did not change', () => {
  it('answers the previous tree when the new one holds the same values', () => {
    const previous = { status: { state: 'running', model: 'aster' }, models: { rows: rows() }, sampled_at_ms: 1 };
    const next = copy(previous);

    expect(shared(previous, next)).toBe(previous);
  });

  it('keeps the identity of every branch a change did not touch, and of none that it did', () => {
    const previous = { status: { state: 'running', model: 'aster' }, models: { rows: rows() }, gpu: { used: 10, total: 32 }, sampled_at_ms: 1 };
    const next = { ...copy(previous), gpu: { used: 11, total: 32 }, sampled_at_ms: 2 };

    const result = shared(previous, next);

    expect(result).toEqual(next);
    expect(result).not.toBe(previous);
    expect(result.status).toBe(previous.status);
    expect(result.models).toBe(previous.models);
    expect(result.models.rows).toBe(previous.models.rows);
    expect(result.gpu).not.toBe(previous.gpu);
    expect(result.gpu).toEqual({ used: 11, total: 32 });
  });

  it('shares a subtree that is equal but new, however deep it sits', () => {
    const previous = { a: { b: { c: { d: [1, 2, { e: 'x' }] } } }, other: 1 };
    const next = { a: { b: { c: { d: [1, 2, { e: 'x' }] } } }, other: 2 };

    const result = shared(previous, next);

    expect(result.a).toBe(previous.a);
    expect(result.a.b.c.d).toBe(previous.a.b.c.d);
    expect(result.other).toBe(2);
  });

  it('keeps the identity of the rows that did not change when one row does', () => {
    const previous = { rows: rows() };
    const changed = rows();
    changed[1] = { key: 'birch', name: 'Birch', fit: { verdict: 'does-not-fit', mib: 31_000 } };

    const result = shared(previous, { rows: changed });

    expect(result.rows).not.toBe(previous.rows);
    expect(result.rows[0]).toBe(previous.rows[0]);
    expect(result.rows[1]).not.toBe(previous.rows[1]);
    expect(result.rows[1]?.fit?.verdict).toBe('does-not-fit');
    expect(result.rows[2]).toBe(previous.rows[2]);
    expect(result.rows[0]?.fit).toBe(previous.rows[0]?.fit);
  });

  it('finds a row by its key when rows come in, go out or move', () => {
    const previous = rows();
    const [aster, birch, cedar] = previous;
    const inserted = shared(previous, [{ key: 'alder', name: 'Alder', fit: null }, ...copy(previous)]);
    const removed = shared(previous, copy(previous).slice(1));
    const moved = shared(previous, copy([cedar, aster, birch]));

    expect(inserted).toHaveLength(4);
    expect(inserted[1]).toBe(aster);
    expect(inserted[2]).toBe(birch);
    expect(inserted[3]).toBe(cedar);
    expect(removed).toEqual([birch, cedar]);
    expect(removed[0]).toBe(birch);
    expect(removed[1]).toBe(cedar);
    expect(moved).toEqual([cedar, aster, birch]);
    expect(moved[0]).toBe(cedar);
    expect(moved[1]).toBe(aster);
    expect(moved[2]).toBe(birch);
  });

  it('finds a row by its id as it finds one by its key', () => {
    const jobs = [
      { id: 'job-1', progress: 0.2 },
      { id: 'job-2', progress: 0.9 },
    ];
    const result = shared(jobs, [{ id: 'job-2', progress: 0.9 }, { id: 'job-1', progress: 0.3 }]);

    expect(result[0]).toBe(jobs[1]);
    expect(result[1]).not.toBe(jobs[0]);
    expect(result[1]).toEqual({ id: 'job-1', progress: 0.3 });
  });

  it('matches by position where rows have no name, or two rows have the same one', () => {
    const plain = [{ n: 1 }, { n: 2 }, { n: 3 }];
    const same = shared(plain, [{ n: 1 }, { n: 2 }, { n: 4 }]);
    const twice = [{ key: 'a', n: 1 }, { key: 'a', n: 2 }];
    const kept = shared(twice, [{ key: 'a', n: 1 }, { key: 'a', n: 3 }]);

    expect(same[0]).toBe(plain[0]);
    expect(same[1]).toBe(plain[1]);
    expect(same[2]).toEqual({ n: 4 });
    expect(kept[0]).toBe(twice[0]);
    expect(kept[1]).toEqual({ key: 'a', n: 3 });
  });

  it('answers the previous array when its values are the same, and a new one for another length', () => {
    const previous = [1, 2, 3];

    expect(shared(previous, [1, 2, 3])).toBe(previous);
    expect(shared(previous, [1, 2, 3, 4])).toEqual([1, 2, 3, 4]);
    expect(shared(previous, [1, 2])).toEqual([1, 2]);
    expect(shared([], [])).toEqual([]);
    expect(shared([{ key: 'a' }], [])).toEqual([]);
    expect(shared([], [{ key: 'a' }])).toEqual([{ key: 'a' }]);
  });

  it('answers the new value where the kind changed, and for a primitive', () => {
    const next = { a: [1] };

    expect(shared({ a: { x: 1 } }, next)).toEqual({ a: [1] });
    expect(shared({ a: [1] }, { a: { x: 1 } })).toEqual({ a: { x: 1 } });
    expect(shared({ a: null }, { a: { x: 1 } })).toEqual({ a: { x: 1 } });
    expect(shared({ a: { x: 1 } }, { a: null })).toEqual({ a: null });
    expect(shared(null, next)).toBe(next);
    expect(shared(undefined, next)).toBe(next);
    expect(shared('a', 'b')).toBe('b');
    expect(shared(1, 1)).toBe(1);
    expect(shared(null, null)).toBeNull();
    expect(shared([1], { 0: 1 })).toEqual({ 0: 1 });
    expect(shared(Number.NaN, Number.NaN)).toBeNaN();
  });

  it('tells a key that is missing from one that is undefined, and a key that came or went', () => {
    const empty: Record<string, unknown> = {};
    const withUndefined: Record<string, unknown> = { a: undefined };

    expect(shared(empty, withUndefined)).toBe(withUndefined);
    expect(shared(withUndefined, empty)).toBe(empty);
    expect(shared({ a: 1 }, { a: 1, b: 2 })).toEqual({ a: 1, b: 2 });
    expect(shared({ a: 1, b: 2 }, { a: 1 })).toEqual({ a: 1 });
    expect(shared({ a: 1, b: 2 }, { a: 1, c: 2 })).toEqual({ a: 1, c: 2 });
    expect(shared({ a: 1 }, { a: 1, b: undefined })).toEqual({ a: 1, b: undefined });
  });

  it('never writes to either input and always answers what `next` holds', () => {
    const previous = frozen({ status: { state: 'running' }, rows: rows(), at: 1 });
    const next = frozen({ status: { state: 'running' }, rows: rows().reverse(), at: 2 });
    const before = JSON.stringify([previous, next]);

    const result = shared(previous, next);

    expect(JSON.stringify([previous, next])).toBe(before);
    expect(result).toStrictEqual(next);
    expect(result.status).toBe(previous.status);
  });

  it('answers a tree that holds `next`s values, however the changes fall', () => {
    // a small deterministic generator: random trees that share some of their branches
    let seed = 7;
    const random = (limit: number): number => {
      seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
      return seed % limit;
    };
    const tree = (depth: number): unknown => {
      const kind = depth === 0 ? random(3) : random(5);
      if (kind === 0) return random(4);
      if (kind === 1) return ['a', 'b', null][random(3)];
      if (kind === 2) return random(2) === 0;
      if (kind === 3) return Array.from({ length: random(4) }, () => tree(depth - 1));
      return Object.fromEntries(Array.from({ length: random(4) }, (_, index) => [random(2) === 0 ? `k${String(index)}` : 'key', tree(depth - 1)]));
    };
    for (let round = 0; round < 400; round += 1) {
      const previous = tree(4);
      const next = random(2) === 0 ? copy(previous) : tree(4);
      const before = JSON.stringify([previous, next]);

      const result = shared(previous, next);

      expect(result).toStrictEqual(next);
      expect(JSON.stringify([previous, next])).toBe(before);
    }
  });
});
