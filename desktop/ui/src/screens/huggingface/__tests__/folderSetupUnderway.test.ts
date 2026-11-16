import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { folderSetupOf, setupUnderway } from '../../../app/setupUnderway';
import { runningFolderSetup } from '../folder';

// A setup of a model folder that is under way, as the daemon lists it: its job is labelled `Set up owner/name
// with edge0`, and it has no progress (`setup` is `null`) while its plan step reads the hub. The panel finds it
// again by that label (the way it finds a download of one file), and the shell counts it as running (a Quit
// would end it, and a second setup is refused) from the plan step on.

const REPO = 'Edge0/Edge0-145B-NVFP4';
const LABEL = `Set up ${REPO} with edge0`;

function job(name: string, change: Partial<JobSnapshot> = {}): JobSnapshot {
  return { ...JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>)[name]), ...change };
}

/** The setup of the folder in its plan step: running, no progress yet. */
const planning = (change: Partial<JobSnapshot> = {}): JobSnapshot => job('begin', { id: 'folder', label: LABEL, setup: null, stage: 'preflight', status: 'running', ...change });
/** The same setup once its chain runs: a driver. */
const chain = (change: Partial<JobSnapshot> = {}): JobSnapshot => job('model_running', { id: 'folder', label: LABEL, ...change });

describe('the label of the setup of a model folder', () => {
  it('names the repository and the engine, and only a repository does', () => {
    expect(folderSetupOf(LABEL)).toEqual({ repo: REPO, engine: 'edge0' });
    expect(folderSetupOf(`  ${LABEL} `)).toEqual({ repo: REPO, engine: 'edge0' });
    // a pair's setup has the pair's label, which has spaces and no repository
    expect(folderSetupOf('Set up Edge0 145B Q3_K with edge0')).toBeNull();
    expect(folderSetupOf('Set up Qwen3 8B with llama-cpp')).toBeNull();
    expect(folderSetupOf(`Download model.gguf of ${REPO}`)).toBeNull();
  });
});

describe('the setup of a folder that is found again', () => {
  it('is found while it is in its plan step, with no progress, and while its chain runs', () => {
    expect(runningFolderSetup([planning()], REPO)?.id).toBe('folder');
    expect(runningFolderSetup([chain()], REPO)?.id).toBe('folder');
    expect(runningFolderSetup([chain({ status: 'queued' })], REPO)?.id).toBe('folder');
    // with no repository it is the newest setup of any folder
    expect(runningFolderSetup([planning()])?.id).toBe('folder');
  });

  it('is the one of the repository asked for, however its case is typed, and not another', () => {
    expect(runningFolderSetup([planning()], REPO.toLowerCase())?.id).toBe('folder');
    expect(runningFolderSetup([planning()], 'Edge0/Edge0-145B-q3k')).toBeNull();
  });

  it('is not an ended setup, a pair setup or a download of one file', () => {
    expect(runningFolderSetup([planning({ status: 'failed' }), chain({ status: 'succeeded' }), chain({ status: 'cancelled' })], REPO)).toBeNull();
    expect(runningFolderSetup([job('model_running'), job('begin', { label: `Download model.gguf of ${REPO}` })], REPO)).toBeNull();
  });
});

describe('the setup that is under way for the shell', () => {
  it('counts a setup of a folder in its plan step as running, as a Quit and a second setup must', () => {
    expect(setupUnderway([planning()])).toMatchObject({ name: 'Edge0-145B-NVFP4' });
    expect(setupUnderway([planning({ status: 'queued' })])).not.toBeNull();
    expect(setupUnderway([planning({ status: 'failed' })])).toBeNull();
  });

  it('names a chain by its setup\'s label, as before, with its job', () => {
    const running = job('model_running');
    expect(setupUnderway([running])).toEqual({ job: running, name: running.setup?.label });
    expect(setupUnderway([job('done'), job('cancelled')])).toBeNull();
  });
});
