import { describe, expect, it } from 'vitest';

import { PairSetupRequestSchema } from '../pairs';
import { JobSnapshotSchema } from '../schemas';
import wire from '../wire/setup-progress.json';
import { differences } from './deepWire';

// T-09Z3 c: the progress of the one-button setup is the driver job's `setup`, and `wire/setup-progress.json` is
// what the Rust types write for it (src/desktop/pair_setup_wire_tests.rs compares it with the types and
// regenerates it). The reader is tolerant, so these tests require that every key and every value arrives
// unchanged, and that no word of the chain reads as `unknown`.

const LEFT_OUT_WHEN_EMPTY = new Set(['model_key', 'engine_version', 'because']);

const jobs = Object.entries(wire.jobs);

describe('what the shell writes for the progress of a setup', () => {
  it('has a job for every point the chain can be at', () => {
    expect(jobs.map(([name]) => name)).toEqual([
      'begin',
      'model_running',
      'skips',
      'found_in_folder',
      'done',
      'cancelled',
      'failed_install',
      'failed_download',
      'failed_add_row',
      'failed_add_found',
      'failed_old_catalog',
      'failed_other_file_there',
      'failed_prepare',
      'failed_start',
      'failed_memory_check',
    ]);
  });

  it('reads every job with every key and every value unchanged', () => {
    for (const [name, raw] of jobs) {
      const found: string[] = [];
      differences(name, raw, JobSnapshotSchema.parse(raw), found, LEFT_OUT_WHEN_EMPTY);
      expect(found, name).toEqual([]);
    }
  });

  it('reads every request the shell takes, and refuses a place it has no word for', () => {
    expect(wire.requests.map((request) => PairSetupRequestSchema.parse(request).placement)).toEqual(['card', 'experts_in_memory', 'processor']);
    for (const request of wire.requests) expect(PairSetupRequestSchema.parse(request)).toEqual(request);
    expect(PairSetupRequestSchema.safeParse({ id: 'a', context: 8192, placement: 'somewhere' }).success).toBe(false);
  });

  it('reads no word as unknown', () => {
    for (const [name, raw] of jobs) {
      const read = JobSnapshotSchema.parse(raw);
      expect(read.setup, name).not.toBeNull();
      expect(JSON.stringify(read.setup), name).not.toContain('unknown');
    }
  });

  it('reads a job that carries no progress, and one whose progress does not read, as having none', () => {
    const plain = { id: 'j', label: 'x', stage: 'complete', status: 'succeeded', progress: null, downloaded_bytes: 0, total_bytes: null, message: '', log_path: '', error: null, result: null };
    expect(JobSnapshotSchema.parse(plain).setup).toBeNull();
    expect(JobSnapshotSchema.parse({ ...plain, setup: 'nonsense' }).setup).toBeNull();
    expect(JobSnapshotSchema.parse({ ...plain, setup: { pair: 'a', label: 'A', now: 'teleport', engine: { state: 'levitating' }, model: null, start: { state: 'failed', because: 'gremlins' } } }).setup).toMatchObject({
      now: 'unknown',
      engine: { state: 'unknown' },
      model: { state: 'unknown' },
      start: { state: 'failed', because: 'unknown' },
      model_key: null,
    });
  });
});
