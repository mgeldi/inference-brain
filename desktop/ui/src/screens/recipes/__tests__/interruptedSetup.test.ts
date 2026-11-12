import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { forgetStarted, readStarted, rememberStarted, startedBy, startedStateOf, type SetupStorage } from '../interruptedSetup';

// WIN-124: the product keeps its jobs in memory, so a setup the end of the app cut off leaves no job.
// The window's record of the setup it started tells that apart from one that ended. The job is one the
// Rust types write (`wire/setup-progress.json`).

function job(change: Partial<JobSnapshot> = {}): JobSnapshot {
  return { ...JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>).begin), ...change };
}

function memory(): SetupStorage & { readonly items: Map<string, string> } {
  const items = new Map<string, string>();
  return {
    items,
    getItem: (key) => items.get(key) ?? null,
    setItem: (key, value) => void items.set(key, value),
    removeItem: (key) => void items.delete(key),
  };
}

describe('a setup the window started', () => {
  it('is interrupted once the product no longer lists its job, as after a restart', () => {
    const storage = memory();
    const running = job({ status: 'running' });
    const tracked: string[] = [];
    startedBy('qwen3.6-35b', (id) => tracked.push(id), storage)(running.id);
    const started = readStarted(storage);

    expect(tracked).toEqual([running.id]);
    expect(startedStateOf(started, [running])).toEqual({ kind: 'listed' });
    expect(startedStateOf(started, [])).toEqual({ kind: 'interrupted', pair: 'qwen3.6-35b' });
  });

  it('has ended when its job did, and nothing is said without a record', () => {
    const storage = memory();
    const ended = job({ status: 'cancelled' });
    rememberStarted({ job: ended.id, pair: 'qwen3.6-35b' }, storage);

    expect(startedStateOf(readStarted(storage), [ended])).toEqual({ kind: 'ended' });
    forgetStarted(storage);
    expect(readStarted(storage)).toBeNull();
    expect(startedStateOf(null, [])).toEqual({ kind: 'none' });
  });

  it('reads a record that is not one as none', () => {
    const storage = memory();
    storage.setItem('ib.setup.started', '{"job": 7}');
    expect(readStarted(storage)).toBeNull();
    storage.setItem('ib.setup.started', 'not json');
    expect(readStarted(storage)).toBeNull();
  });
});
