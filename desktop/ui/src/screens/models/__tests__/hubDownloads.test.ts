import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { hubDownloadsOf, setupDownloadsOf } from '../HubDownloads';

// A download from Hugging Face adds its card only once the file is verified, so while it ran
// it was visible nowhere once the sheet was closed. The jobs are the shape the Rust types write
// (`wire/setup-progress.json`), relabelled as the product service labels a download.

const begin = JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>).begin);

function download(id: string, change: Partial<JobSnapshot> = {}): JobSnapshot {
  return {
    ...begin,
    id,
    label: 'Download Qwen3-0.6B-Q8_0.gguf of unsloth/Qwen3-0.6B-GGUF',
    stage: 'downloading',
    status: 'running',
    progress: 0.25,
    setup: null,
    ...change,
  };
}

describe('the downloads of the hub on the Models screen', () => {
  it('shows a running download no card shows, with its file and percent', () => {
    const [shown] = hubDownloadsOf([download('a')], new Set());
    expect(shown).toMatchObject({ file: 'Qwen3-0.6B-Q8_0.gguf', percent: 25 });
  });

  it('leaves out one that ended, one a card shows, and the one a setup runs for its pair', () => {
    expect(hubDownloadsOf([download('a', { status: 'succeeded' })], new Set())).toEqual([]);
    expect(hubDownloadsOf([download('a')], new Set(['a']))).toEqual([]);
    const driver = { ...begin, status: 'running' as const, setup: begin.setup === null ? null : { ...begin.setup, now: 'model' as const } };
    expect(hubDownloadsOf([driver, download('a')], new Set()).map((shown) => shown.job.id)).toEqual([driver.id]);
  });

  it('shows a running setup outside the wizard, named after its model, with its progress (WIN-166)', () => {
    if (begin.setup === null) throw new Error('the wire job drives a setup');
    const driver = { ...begin, id: 's', status: 'running' as const, progress: null, downloaded_bytes: 3, total_bytes: 12 };

    expect(setupDownloadsOf([driver])).toEqual([{ job: driver, percent: 25, file: begin.setup.label, setup: begin.setup }]);
    expect(setupDownloadsOf([{ ...driver, status: 'cancelled' }])).toEqual([]);
    expect(setupDownloadsOf([download('a')])).toEqual([]);
  });
});
