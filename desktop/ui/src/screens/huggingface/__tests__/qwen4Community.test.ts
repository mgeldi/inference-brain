import { describe, expect, it } from 'vitest';
import { backendCatalog } from '../../engines/backendCatalog';
import { heretic, openUncensored } from '../qwen4Community';
import { releaseChoices } from '../releaseModels';

describe('reviewed Qwen4 community artifacts', () => {
  it('carries provenance and each reviewed shard through every compatible catalog target', () => {
    for (const [engine, models] of [
      ['llama-cpp', [openUncensored, heretic]],
      ['strata', [heretic]],
      ['polystrata', [heretic]],
      ['freetoken', [openUncensored, heretic]],
    ] as const) {
      for (const model of models) {
        const entry = backendCatalog(engine, 'linux').find((row) => row.target.repo === model.repo);
        expect(entry?.provenance).toBe('community');
        expect(entry?.source).toBe(model.source);
        expect(entry?.target.file).toBe(model.file);
        expect(entry?.target.release.reviewedShards).toEqual(model.reviewedShards);
        expect(model.reviewedShards.every((pin) => /^[0-9a-f]{64}$/u.test(pin))).toBe(true);
      }
    }
    expect(releaseChoices('linux', 'polystrata').some((choice) => choice.repo === openUncensored.repo)).toBe(false);
  });
});
