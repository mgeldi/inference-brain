import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { downloadStateOf, forgetDownload, readDownload, rememberDownload, type StartedDownload } from '../downloadRecord';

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

// A split model is one job; its record keeps every part, so a download the app's end cut off is asked
// for again whole (the parts in place are passed over).
describe('a split model', () => {
  it('is remembered with its parts, and one with a part that is none is not a record', () => {
    const storage = memory();
    const split: StartedDownload = { ...started, parts: [{ file: 'IQ2_XS-00002-of-00002.gguf', expected_sha256: 'cd'.repeat(32) }] };
    rememberDownload(split, storage);
    expect(readDownload(storage)).toEqual(split);
    expect(downloadStateOf(split, [job('succeeded')], []).kind).toBe('ended');
    expect(downloadStateOf(split, [], [])).toEqual({ kind: 'interrupted', download: split });
    rememberDownload({ ...split, parts: [{ file: 'x' }] } as unknown as StartedDownload, storage);
    expect(readDownload(storage)).toBeNull();
  });
});
