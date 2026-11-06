import { describe, expect, it } from 'vitest';

import type { JobSnapshot, Notice } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import { INITIAL_STATE, reduce, toastOf, type Action, type AppState } from '../store';

// T-09Q (after its review, T-09S): a download whose row the library refused while no panel follows
// it must reach the person. The core tells each such job once, as the notice `download_not_added`
// (src/desktop/unadded.rs), so that a reloaded page does not tell it again: the store only turns the
// notice into a toast. A panel that follows the job says it in place and the store stays silent.
// The library's words are not part of the notice: they can hold the catalog's path.

const NOTICE: Notice = { kind: 'download_not_added', job: 'd1', file: 'borealis-27b.gguf' };

function run(actions: readonly Action[], from: AppState = INITIAL_STATE): AppState {
  return actions.reduce(reduce, from);
}

describe('the notice of a download that was not added', () => {
  it('is one toast with the file’s name and no words of the library', () => {
    const state = run([{ kind: 'notice', notice: NOTICE }]);

    expect(state.toasts).toHaveLength(1);
    expect(state.toasts[0]).toMatchObject({
      kind: 'warn',
      title: 'hf.unadded.title',
      description: 'hf.unadded.body',
      values: { file: 'borealis-27b.gguf' },
    });
    expect(Object.keys(state.toasts[0]?.values ?? {})).toEqual(['file']);
    expect(toastOf(NOTICE)).toEqual({
      kind: 'warn',
      title: 'hf.unadded.title',
      description: 'hf.unadded.body',
      values: { file: 'borealis-27b.gguf' },
    });
  });

  it('is not a toast while a panel follows the job: that panel says it in place', () => {
    const watched = run([{ kind: 'watch-job', id: 'd1' }, { kind: 'notice', notice: NOTICE }]);

    expect(watched.toasts).toEqual([]);
  });

  it('is a toast for a job whose panel went away before the job ended', () => {
    const state = run([{ kind: 'watch-job', id: 'd1' }, { kind: 'unwatch-job', id: 'd1' }, { kind: 'notice', notice: NOTICE }]);

    expect(state.toasts).toHaveLength(1);
  });

  it('is a toast for a job another panel does not follow', () => {
    const state = run([{ kind: 'watch-job', id: 'other' }, { kind: 'notice', notice: NOTICE }]);

    expect(state.toasts).toHaveLength(1);
  });

  it('is not made of the product snapshot: a finished job that was not added is no toast by itself', async () => {
    // The page was reloaded and reads the whole snapshot again, with the finished job in it: the
    // core told that job before, so the page says nothing. A notice is the only way in.
    const finished: JobSnapshot = {
      id: 'd1',
      label: 'Hugging Face download acme-labs/borealis-27b-it-GGUF borealis-27b.gguf',
      stage: 'complete',
      status: 'succeeded',
      progress: 1,
      downloaded_bytes: 1,
      total_bytes: 1,
      message: '',
      log_path: '',
      error: null,
      result: { repo: 'acme-labs/borealis-27b-it-GGUF', file: 'borealis-27b.gguf', add_error: 'the daemon runs another catalog now' },
      setup: null,
    };
    const product = { ...(await loadScenario('ready')).product, jobs: [finished] };

    const state = run([{ kind: 'product', snapshot: product }]);

    expect(state.toasts).toEqual([]);
  });

  it('keeps watching idempotent', () => {
    const watched = run([{ kind: 'watch-job', id: 'd1' }, { kind: 'watch-job', id: 'd1' }]);

    expect(watched.watched).toEqual(['d1']);
    expect(reduce(watched, { kind: 'unwatch-job', id: 'nothing' })).toBe(watched);
  });
});
