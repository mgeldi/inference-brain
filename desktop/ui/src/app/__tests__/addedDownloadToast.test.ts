import { describe, expect, it } from 'vitest';

import type { JobSnapshot, ProductSnapshot } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import { addedRowOf, INITIAL_STATE, reduce, type Action, type AppState } from '../store';

// F9: a download that ended with its row written takes the person to that model. While a panel is
// looking at the download the panel says so in place, and the store keeps quiet; a download that
// ends with no panel in front of the person is the store's to tell — one toast, naming the model and
// offering "Open" for its page. The core tells a notice once per job; the window tells this fact once
// per job too, and the jobs a page read in its first snapshot are not news to anybody.

const LABEL = 'Hugging Face download acme-labs/borealis-27b-it-GGUF borealis-27b.gguf';

function job(change: Partial<JobSnapshot> = {}): JobSnapshot {
  return {
    id: 'dl-1',
    label: LABEL,
    stage: 'complete',
    status: 'succeeded',
    progress: 1,
    downloaded_bytes: 10,
    total_bytes: 10,
    message: '',
    log_path: '',
    error: null,
    result: {
      repo: 'acme-labs/borealis-27b-it-GGUF',
      file: 'borealis-27b.gguf',
      path: '~/.local/share/inference-brain/models/acme-labs/borealis-27b-it-GGUF/borealis-27b.gguf',
      bytes: 10,
      sha256: 'a'.repeat(64),
      licence: 'apache-2.0',
      added: { key: 'borealis-27b-2', name: 'borealis-27b' },
      add_error: null,
    },
    setup: null,
    ...change,
  };
}

function run(actions: readonly Action[], from: AppState = INITIAL_STATE): AppState {
  return actions.reduce(reduce, from);
}

async function snapshotWith(jobs: JobSnapshot[]): Promise<ProductSnapshot> {
  return { ...(await loadScenario('ready')).product, jobs };
}

describe('the end of a download that added its row', () => {
  it('is one toast naming the model and offering to open it', async () => {
    const empty = run([{ kind: 'product', snapshot: await snapshotWith([]) }]);
    const state = run([{ kind: 'product', snapshot: await snapshotWith([job()]) }], empty);

    expect(state.toasts).toHaveLength(1);
    expect(state.toasts[0]).toMatchObject({
      kind: 'good',
      title: 'models.added',
      values: { model: 'borealis-27b' },
      action: 'openModel',
      modelKey: 'borealis-27b-2',
    });
    expect(state.toldDownloads).toEqual(['dl-1']);
  });

  it('is not said twice: the shell sends the product again every second, with the finished job in it', async () => {
    const empty = run([{ kind: 'product', snapshot: await snapshotWith([]) }]);
    const once = run([{ kind: 'product', snapshot: await snapshotWith([job()]) }], empty);
    const twice = run([{ kind: 'product', snapshot: await snapshotWith([job()]) }], once);

    expect(twice.toasts).toHaveLength(1);
    expect(twice.toldDownloads).toEqual(['dl-1']);
  });

  it('is said for a job that came alone, and the rest of the product stays the object the page holds', async () => {
    const empty = run([{ kind: 'product', snapshot: await snapshotWith([]) }]);
    const state = run([{ kind: 'product-jobs', jobs: [job()] }], empty);

    expect(state.toasts).toHaveLength(1);
    expect(state.product?.jobs).toHaveLength(1);
    expect(state.product?.catalog).toBe(empty.product?.catalog);
    expect(run([{ kind: 'product-jobs', jobs: [job()] }]).product).toBeNull();
  });

  it('is left to a panel that follows the job, and the panel took the telling', async () => {
    const empty = run([{ kind: 'product', snapshot: await snapshotWith([]) }]);
    const watched = run([{ kind: 'watch-job', id: 'dl-1' }, { kind: 'product', snapshot: await snapshotWith([job()]) }], empty);
    expect(watched.toasts).toEqual([]);
    expect(watched.toldDownloads).toEqual(['dl-1']);

    // The panel went away after it read the end: the store does not say it a second time.
    const later = run([{ kind: 'unwatch-job', id: 'dl-1' }, { kind: 'product', snapshot: await snapshotWith([job()]) }], watched);
    expect(later.toasts).toEqual([]);
  });

  it('is no toast at all for the jobs a page read when it opened: they ended before anybody was looking', async () => {
    const state = run([{ kind: 'product', snapshot: await snapshotWith([job()]) }]);

    expect(state.toasts).toEqual([]);
    expect(state.toldDownloads).toEqual(['dl-1']);
  });

  it('is not made of a download that left its file without a row, a search, a failed download, or a job with no result', async () => {
    const refused = job({ result: { repo: 'a/b', file: 'b.gguf', add_error: 'the catalog moved' } });
    const search = job({ id: 's-1', label: 'Hugging Face search aster', stage: 'complete', result: { hits: [], count: 0 } });
    const failed = job({ id: 'f-1', status: 'failed', error: 'the hub closed the connection' });
    const running = job({ id: 'r-1', status: 'running', stage: 'downloading' });
    const state = run([{ kind: 'product', snapshot: await snapshotWith([refused, search, failed, running]) }]);

    expect(state.toasts).toEqual([]);
    expect(state.toldDownloads).toEqual([]);
  });

  it('reads the row of a job result only, and nothing of any other shape', () => {
    expect(addedRowOf(job())).toEqual({ key: 'borealis-27b-2', name: 'borealis-27b' });
    expect(addedRowOf(job({ result: null }))).toBeNull();
    expect(addedRowOf(job({ status: 'running' }))).toBeNull();
    expect(addedRowOf(job({ result: { repo: 'a/b', file: 'b.gguf', path: '~', bytes: 1, sha256: 'a', added: null } }))).toBeNull();
    expect(addedRowOf({ ...job(), result: 'a string' })).toBeNull();
  });
});
