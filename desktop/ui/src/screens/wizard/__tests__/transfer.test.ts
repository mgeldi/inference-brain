import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { createI18n, NBSP } from '../../../i18n';
import { rowsOf, transferKeyOf } from '../setupJob';
import { RATE_WINDOW_MS, transferOf, withSample, type Sample } from '../transfer';

// WIN-165: a 78 GB download showed its bytes and percent but no rate and no time left. The window works
// both out from the byte counts the snapshots bring, with the time it saw them.

const MB = 1024 * 1024;

const feed = (pairs: readonly (readonly [number, number])[]): readonly Sample[] =>
  pairs.reduce<readonly Sample[]>((samples, [at, bytes]) => withSample(samples, { at, bytes }), []);

describe('the rate of a download', () => {
  it('is the bytes over the time between the first and the last sample, with the time left at that rate', () => {
    const samples = feed([
      [0, 0],
      [1_000, 40 * MB],
      [4_000, 160 * MB],
    ]);
    expect(transferOf(samples, 1_000 * MB)).toEqual({ bytesPerSecond: 40 * MB, secondsLeft: 21 });
    expect(transferOf(samples, null)).toEqual({ bytesPerSecond: 40 * MB, secondsLeft: null });
  });

  it('says nothing before two seconds of counts, or when nothing moved', () => {
    expect(transferOf(feed([[0, 0]]), 100)).toBeNull();
    expect(transferOf(feed([[0, 0], [1_500, 10 * MB]]), 100 * MB)).toBeNull();
    expect(transferOf(feed([[0, 5], [5_000, 5]]), 100)).toBeNull();
  });

  it('forgets the counts older than its window and starts over when the count goes back', () => {
    const old = feed([[0, 0], [RATE_WINDOW_MS + 5_000, 10 * MB], [RATE_WINDOW_MS + 10_000, 20 * MB]]);
    expect(old[0]?.at).toBe(RATE_WINDOW_MS + 5_000);
    expect(transferOf(old, null)?.bytesPerSecond).toBe(2 * MB);
    expect(withSample(old, { at: RATE_WINDOW_MS + 11_000, bytes: 1 })).toEqual([{ at: RATE_WINDOW_MS + 11_000, bytes: 1 }]);
  });
});

describe('the rate under the bar of the setup', () => {
  const job = (change: Partial<JobSnapshot> = {}) => {
    const read = JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>).model_running);
    if (read.setup === null) throw new Error('model_running carries progress');
    return { ...read, ...change, setup: read.setup };
  };

  it('stands under the downloading row only, in both languages', () => {
    const shown = job();
    const transfer = { bytesPerSecond: 45 * MB, secondsLeft: 25 * 60 };
    const en = rowsOf(createI18n('en'), { job: shown, setup: shown.setup, engine: 'llama.cpp', transfer });
    expect(en.map((row) => row.pace)).toEqual([null, `45.0${NBSP}MB/s · about 25${NBSP}min left`, null]);
    const de = rowsOf(createI18n('de'), { job: shown, setup: shown.setup, engine: 'llama.cpp', transfer });
    expect(de[1]?.pace).toMatch(/^45,0.MB\/s · noch etwa 25.Min\.$/);
    expect(rowsOf(createI18n('en'), { job: shown, setup: shown.setup, engine: 'llama.cpp' })[1]?.pace).toBeNull();
  });

  it('starts over for each job, part and stage, and has no key outside a download', () => {
    const shown = job();
    expect(transferKeyOf(shown, shown.setup)).toBe(`${shown.id}:model`);
    expect(transferKeyOf({ ...shown, stage: 'verifying' }, shown.setup)).toBeNull();
    expect(transferKeyOf({ ...shown, status: 'succeeded' }, shown.setup)).toBeNull();
  });
});
