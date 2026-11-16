import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { createI18n } from '../../../i18n';
import { rowsOf } from '../setupJob';

// The one-button setup keeps only the English words of the install job it ran (`pairs/chain.rs`, `words_of`),
// and its own `error` is that text. The install job itself is in the snapshot's list with the cause it ended
// for (`error_code`, `found`, `wanted`), so the engine row says the cause in the window's language: a
// German window does not show the English refusal of a build that finds a tool missing.

const en = createI18n('en');
const de = createI18n('de');

const MISSING = 'building this engine needs tools that are missing on this PC: nvcc, ninja';

function driver(change: Partial<JobSnapshot> = {}): JobSnapshot & { readonly setup: NonNullable<JobSnapshot['setup']> } {
  const read = JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>).failed_install);
  if (read.setup === null) throw new Error('no progress');
  return { ...read, id: 'driver', error: MISSING, ...change, setup: read.setup };
}

function install(change: Partial<JobSnapshot> = {}): JobSnapshot {
  return {
    id: 'install',
    label: 'Install Edge0 0.2.0',
    stage: 'installing',
    status: 'failed',
    progress: null,
    downloaded_bytes: 0,
    total_bytes: null,
    message: 'Install Edge0 0.2.0',
    log_path: 'logs/jobs/install.log',
    error: MISSING,
    result: { error_code: 'build_tools_missing', wanted: 'nvcc, ninja' },
    setup: null,
    ...change,
  };
}

const engineRow = (i18n: typeof en, jobs: readonly JobSnapshot[], job = driver()) => rowsOf(i18n, { job, setup: job.setup, engine: 'Edge0', jobs })[0];

describe('the engine row of a setup whose install was refused for a cause the window words', () => {
  it('says the cause in the language of the window', () => {
    expect(engineRow(en, [driver(), install()])?.words).toBe(
      'Building this engine needs tools that are missing on this PC: nvcc, ninja. Install them with the system’s package manager and try again.',
    );
    expect(engineRow(de, [driver(), install()])?.words).toBe(
      'Zum Bauen dieser Engine fehlen auf diesem PC Werkzeuge: nvcc, ninja. Über die Paketverwaltung des Systems installieren und es erneut versuchen.',
    );
    expect(engineRow(de, [driver(), install()])).toMatchObject({ part: 'engine', state: 'failed' });
  });

  it('words a tool that is too old with what was found and what is needed', () => {
    const old = install({ error: 'CMake 3.22.1 is too old', result: { error_code: 'build_tool_old', found: 'CMake 3.22.1', wanted: '3.24' } });
    expect(engineRow(de, [driver({ error: 'CMake 3.22.1 is too old' }), old], driver({ error: 'CMake 3.22.1 is too old' }))?.words).toBe(
      'CMake 3.22.1 ist zu alt, um diese Engine zu bauen. Nötig ist Version 3.24 oder neuer. Aktualisieren und es erneut versuchen.',
    );
  });

  it('finds the install among other jobs, whichever comes first', () => {
    const other = install({ id: 'other', error: 'something else', result: { error_code: 'disk_full' } });
    expect(engineRow(de, [other, driver(), install()])?.words).toMatch(/^Zum Bauen dieser Engine fehlen/);
    expect(engineRow(de, [install(), other, driver()])?.words).toMatch(/^Zum Bauen dieser Engine fehlen/);
  });
});

describe('the engine row when there is nothing to word', () => {
  it('keeps the daemon’s words without the install job in the list, or without a list', () => {
    expect(engineRow(de, [driver()])?.words).toBe(MISSING);
    expect(rowsOf(de, { job: driver(), setup: driver().setup, engine: 'Edge0' })[0]?.words).toBe(MISSING);
  });

  it('keeps them for an install that says another thing, one that has no cause, and one this build has no words for', () => {
    expect(engineRow(de, [driver(), install({ error: 'another sentence' })])?.words).toBe(MISSING);
    expect(engineRow(de, [driver(), install({ result: null })])?.words).toBe(MISSING);
    expect(engineRow(de, [driver(), install({ result: { error_code: 'a_cause_of_a_later_release' } })])?.words).toBe(MISSING);
  });

  it('does not take a job that did not fail, nor the driver itself', () => {
    expect(engineRow(de, [driver(), install({ status: 'succeeded' })])?.words).toBe(MISSING);
    expect(engineRow(de, [driver({ result: { error_code: 'build_tools_missing', wanted: 'x' } })])?.words).toBe(MISSING);
  });

  it('words only the engine part: a model that failed to download keeps the daemon’s words', () => {
    const failed = JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>).failed_download);
    const rows = rowsOf(de, { job: failed, setup: failed.setup ?? driver().setup, engine: 'Edge0', jobs: [install({ error: failed.error })] });
    expect(rows[1]?.words).toBe('huggingface.co answered 503 (Service Unavailable)');
  });
});
