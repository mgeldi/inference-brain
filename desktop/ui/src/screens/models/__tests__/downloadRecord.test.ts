import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { claimNextPart, downloadStateOf, forgetDownload, readDownload, releaseClaim, rememberDownload, type StartedDownload } from '../downloadRecord';

// A Hugging Face download the end of the app cut off was mentioned nowhere after the
// restart, while its partial waited in staging. The window remembers the download it started; a job
// the product no longer lists, for a file that is no model here, was interrupted.

const begin = JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>).begin);
const started: StartedDownload = { job: 'j-1', repo: 'unsloth/Qwen3-4B-GGUF', file: 'Qwen3-4B-Q6_K.gguf', sha256: 'ab'.repeat(32), add: null };

function memory(): Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> {
  const kept = new Map<string, string>();
  return {
    getItem: (key) => kept.get(key) ?? null,
    setItem: (key, value) => {
      kept.set(key, value);
    },
    removeItem: (key) => {
      kept.delete(key);
    },
  };
}

function job(status: JobSnapshot['status']): JobSnapshot {
  return { ...begin, id: 'j-1', status, setup: null };
}

describe('a download the end of the app cut off', () => {
  it('is interrupted when the product no longer lists its job and its file is no model here', () => {
    expect(downloadStateOf(started, [], [])).toEqual({ kind: 'interrupted', download: started });
    expect(downloadStateOf(started, [], [{ file: 'C:\\models\\other.gguf' }]).kind).toBe('interrupted');
  });

  it('is the job\'s while the product lists it, and ended once its file is a model here', () => {
    expect(downloadStateOf(started, [job('running')], []).kind).toBe('listed');
    expect(downloadStateOf(started, [job('succeeded')], []).kind).toBe('ended');
    expect(downloadStateOf(started, [], [{ file: 'C:\\models\\unsloth\\Qwen3-4B-GGUF\\Qwen3-4B-Q6_K.gguf' }]).kind).toBe('ended');
    expect(downloadStateOf(null, [], []).kind).toBe('none');
  });

  it('is remembered with the request that started it, and forgotten', () => {
    const storage = memory();
    rememberDownload(started, storage);
    expect(readDownload(storage)).toEqual(started);
    forgetDownload(storage);
    expect(readDownload(storage)).toBeNull();
  });
});

// Found natively: a split model (two parts) downloaded from the wizard's step stopped after the first
// part once the step was left, with no row and nothing offered, while the panel said the download
// goes on. The parts still to come are in the record, and the next one is taken once.
describe('a split model whose panel was left', () => {
  const add = { key: 'swift', display_name: 'Swift', backend: 'strata', runtime_id: 'strata', context: 32768, fields: {} };
  const split: StartedDownload = { ...started, file: 'IQ2_XS-00002-of-00002.gguf', queue: [{ file: 'IQ2_XS-00001-of-00002.gguf', sha256: 'cd'.repeat(32), add }] };

  it('starts the next part when one ends well, and only once', () => {
    const storage = memory();
    rememberDownload(split, storage);
    expect(readDownload(storage)).toEqual(split);
    expect(downloadStateOf(split, [job('succeeded')], []).kind).toBe('next');
    expect(downloadStateOf(split, [job('failed')], []).kind).toBe('ended');
    const claimed = claimNextPart('j-1', storage);
    expect(claimed?.next.file).toBe('IQ2_XS-00001-of-00002.gguf');
    expect(claimed?.download.add).toEqual(add);
    // The second caller in the window finds it taken, and the record reads as in flight.
    expect(claimNextPart('j-1', storage)).toBeNull();
    expect(downloadStateOf(readDownload(storage), [job('succeeded')], []).kind).toBe('listed');
    // A refused request puts the record back, to be taken again.
    if (claimed === null) throw new Error('claimed');
    releaseClaim(claimed, storage);
    expect(readDownload(storage)).toEqual(split);
    // The last part has no queue: its end is the end of the download.
    rememberDownload({ ...claimed.download, job: 'j-2' }, storage);
    expect(downloadStateOf(readDownload(storage), [{ ...job('succeeded'), id: 'j-2' }], []).kind).toBe('ended');
  });
});