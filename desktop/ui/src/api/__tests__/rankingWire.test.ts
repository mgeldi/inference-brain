import { describe, expect, it } from 'vitest';

import { EngineRankingSchema, NO_RANKING, SnapshotRankingSchema } from '../ranking';
import rankingWire from '../wire/ranking.json';

// R2-1: the recommendation of an engine is the library's. `wire/ranking.json` is what the Rust types
// write for `engine_ranking` (src/product/engine_recommendation/wire_tests.rs compares it with the
// types and regenerates it). The reader is tolerant and turns a word it does not know into
// `unknown`, which would hide a word the Rust side renamed, so each test requires that nothing that
// was written reads as `unknown`.

const CASES = Object.keys(rankingWire) as (keyof typeof rankingWire)[];

function read(name: keyof typeof rankingWire) {
  return EngineRankingSchema.parse(rankingWire[name]);
}

describe('what the shell writes for the engine ranking', () => {
  it('reads every case with no word turning into "unknown"', () => {
    expect(CASES.length).toBeGreaterThanOrEqual(10);
    for (const name of CASES) {
      const ranking = read(name);
      expect(ranking.basis, name).not.toBe('unknown');
      expect(ranking.engines.length, name).toBe(8);
      for (const engine of ranking.engines) {
        expect(engine.route.kind, `${name}/${engine.backend}`).not.toBe('unknown');
        for (const reason of [...engine.reasons, ...engine.cautions]) expect(reason.code, `${name}/${engine.backend}`).not.toBe('unknown');
        if (engine.route.kind === 'unavailable' && engine.route.because === 'needs_gpu') {
          expect(engine.route.vendors, `${name}/${engine.backend}`).not.toContain('unknown');
        }
      }
    }
  });

  it('lists every engine once, in place order, and recommends at most the first one', () => {
    for (const name of CASES) {
      const { engines } = read(name);
      expect(engines.map((engine) => engine.place), name).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
      expect(new Set(engines.map((engine) => engine.backend)).size, name).toBe(8);
      const recommended = engines.filter((engine) => engine.recommended);
      expect(recommended.length, name).toBeLessThanOrEqual(1);
      const first = engines[0];
      expect(first?.recommended, name).toBe(first?.route.kind !== 'unavailable');
    }
  });

  it('puts Strata first on the fixture machine, with the reasons and the route', () => {
    const [first] = read('nvidia_linux').engines;
    expect(first).toMatchObject({ backend: 'strata', place: 1, recommended: true, route: { kind: 'automatic' } });
    expect(first?.reasons.map((reason) => reason.code)).toEqual(['moe_offload']);
    expect(first?.cautions.map((reason) => reason.code)).toEqual(['prepared_models']);
    expect(read('nvidia_linux').basis).toBe('declared');
  });

  it('carries the figure and the build of a measurement, and changes the order with a newer build', () => {
    const strata = read('nvidia_linux_strata_measured_faster');
    expect(strata.basis).toBe('measured');
    expect(strata.engines[0]?.backend).toBe('strata');
    expect(strata.engines[0]?.reasons[0]).toMatchObject({ code: 'measured_fastest', build: '0.1.69', tokensPerSecond: 100, buildDiffers: false });
    // The product installs a build that was not measured: the newest figure speaks, and says it is another build.
    const llama = read('nvidia_linux_llama_newer_build_faster');
    expect(llama.engines[0]?.backend).toBe('llama-cpp');
    expect(llama.engines[0]?.reasons[0]).toMatchObject({ code: 'measured_fastest', build: 'b12000', tokensPerSecond: 130, buildDiffers: true });
    expect(llama.engines.find((engine) => engine.backend === 'strata')?.reasons[0]).toMatchObject({
      code: 'measured_slower',
      fastest: 'llama-cpp',
    });
    // The build the product installs was measured slower than Strata: Strata keeps the top.
    const pinned = read('nvidia_linux_llama_pinned_build_slower');
    expect(pinned.engines[0]?.backend).toBe('strata');
    expect(pinned.engines.find((engine) => engine.backend === 'llama-cpp')?.reasons[0]).toMatchObject({
      code: 'measured_slower',
      build: 'b12774',
      fastest: 'strata',
      buildDiffers: false,
    });
  });

  it('says what cannot be used and why', () => {
    const amd = read('amd_linux').engines.find((engine) => engine.backend === 'vllm');
    expect(amd?.route).toEqual({ kind: 'unavailable', because: 'needs_gpu', vendors: ['nvidia'] });
    expect(amd?.reasons).toEqual([]);
    expect(amd?.cautions).toEqual([]);
    const windows = read('nvidia_windows').engines;
    expect(windows.find((engine) => engine.backend === 'vllm')?.route).toEqual({ kind: 'automatic' });
    expect(windows.find((engine) => engine.backend === 'ninfer')?.route).toEqual({ kind: 'automatic' });
    expect(windows.find((engine) => engine.backend === 'polystrata')?.route).toEqual({ kind: 'automatic' });
    expect(read('mac').engines.every((engine) => !engine.recommended)).toBe(true);
    expect(read('nvidia_linux_measurements_unreadable').basis).toBe('unreadable');
    expect(read('nvidia_linux_one_file_skipped').skipped).toEqual(['broken.toml']);
  });
});

describe('a producer that says less or more than this build knows', () => {
  it('reads an absent ranking as an empty one', () => {
    expect(SnapshotRankingSchema.parse(undefined)).toEqual(NO_RANKING);
    expect(SnapshotRankingSchema.parse(null)).toEqual(NO_RANKING);
    expect(NO_RANKING.engines).toEqual([]);
  });

  it('drops an entry that does not read instead of failing the whole ranking', () => {
    const read = EngineRankingSchema.parse({
      basis: 'declared',
      engines: [
        { place: 1, recommended: true, route: { kind: 'adopt' }, reasons: [] },
        'not an engine',
        { backend: 'strata', place: 2, route: { kind: 'adopt' }, reasons: [7, { code: 'moe_offload' }, null], cautions: 'none' },
      ],
    });
    expect(read.engines.map((engine) => engine.backend)).toEqual(['strata']);
    expect(read.engines[0]?.reasons.map((reason) => reason.code)).toEqual(['moe_offload']);
    expect(read.engines[0]?.cautions).toEqual([]);
    expect(read.skipped).toEqual([]);
  });

  it('reads a word it does not know as "unknown" and keeps the rest', () => {
    const read = EngineRankingSchema.parse({
      basis: 'telepathy',
      engines: [{ backend: 'llama-cpp', place: 1, recommended: true, route: { kind: 'teleport' }, reasons: [{ code: 'new_reason' }] }],
    });
    expect(read.basis).toBe('unknown');
    expect(read.engines[0]?.route).toEqual({ kind: 'unknown' });
    expect(read.engines[0]?.reasons[0]?.code).toBe('unknown');
  });
});
