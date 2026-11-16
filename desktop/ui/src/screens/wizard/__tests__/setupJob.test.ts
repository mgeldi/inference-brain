import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { fixturePairs } from '../../../api/fixturePairs';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { createI18n, NBSP } from '../../../i18n';
import { NO_SETUP, afterSuccess, driversOf, engineNameOf, failureOf, lowerMemory, pairOfSetup, partialBytes, rowsOf, setupFactOf, setupViewOf } from '../setupJob';

// What the recommendation step does with the driver job of the one-button setup. The jobs are the
// ones the Rust types write (`wire/setup-progress.json`), read with the schema the window reads the real ones with.

const en = createI18n('en');
const de = createI18n('de');

function job(name: string, change: Partial<JobSnapshot> = {}): JobSnapshot & { readonly setup: NonNullable<JobSnapshot['setup']> } {
  const raw = (wire.jobs as Record<string, unknown>)[name];
  const read = JobSnapshotSchema.parse(raw);
  if (read.setup === null) throw new Error(`${name} carries no progress`);
  return { ...read, ...change, setup: read.setup };
}

const product = { pairs: fixturePairs('card32'), runtimes: [] };

const plain = (id: string): JobSnapshot => ({ ...job('begin'), id, setup: null, status: 'succeeded' });

describe('the view of the step', () => {
  it('is the choice when no setup was ever started', () => {
    expect(setupViewOf([], NO_SETUP)).toEqual({ kind: 'choose' });
    expect(setupViewOf([plain('a'), plain('b')], NO_SETUP)).toEqual({ kind: 'choose' });
  });

  it('shows a chain that runs, whoever started it', () => {
    const running = job('model_running', { id: 'run' });
    const view = setupViewOf([plain('x'), running], NO_SETUP);
    expect(view).toMatchObject({ kind: 'running', job: { id: 'run' } });
    // a queued job counts as running
    expect(setupViewOf([{ ...running, status: 'queued' }], NO_SETUP).kind).toBe('running');
    // and it wins over an older failure the window started
    const failed = job('failed_download', { id: 'old' });
    expect(setupViewOf([running, failed], { tracked: 'old', dismissed: null }).kind).toBe('running');
  });

  it('shows the end of the chain this window started: failed, cancelled, done', () => {
    for (const [name, kind] of [['failed_download', 'failed'], ['cancelled', 'cancelled'], ['done', 'done']] as const) {
      const ended = job(name, { id: name });
      expect(setupViewOf([ended], { tracked: name, dismissed: null }).kind, name).toBe(kind);
      // a window that did not start it shows no cancel and no success of another window
      if (kind !== 'failed') expect(setupViewOf([ended], NO_SETUP).kind, name).toBe('choose');
    }
  });

  it('shows the last failure to a window that opens after it, until the person moves on from it', () => {
    const failed = job('failed_start', { id: 'f1' });
    expect(setupViewOf([failed], NO_SETUP).kind).toBe('failed');
    expect(setupViewOf([failed], { tracked: null, dismissed: 'f1' }).kind).toBe('choose');
    // a newer failure is not the one that was dismissed
    expect(setupViewOf([job('failed_start', { id: 'f2' }), failed], { tracked: null, dismissed: 'f1' })).toMatchObject({ kind: 'failed', job: { id: 'f2' } });
  });

  it('says what resume needs: a chain runs, the last one failed, or nothing', () => {
    expect(setupFactOf([])).toBeNull();
    expect(setupFactOf([job('begin')])).toBe('active');
    expect(setupFactOf([job('failed_install')])).toBe('failed');
    expect(setupFactOf([job('done')])).toBeNull();
    expect(setupFactOf([job('cancelled')])).toBeNull();
    // the newest decides
    expect(setupFactOf([job('done', { id: 'new' }), job('failed_install', { id: 'old' })])).toBeNull();
    expect(driversOf([plain('x'), job('begin')])).toHaveLength(1);
  });
});

describe('where the chain goes after it ended', () => {
  it('goes on to the loading step with the model when it started it, and stays when another model runs', () => {
    expect(afterSuccess(job('done').setup)).toEqual({ step: 'load', key: 'qwen3-8b' });
    expect(afterSuccess(job('found_in_folder').setup)).toEqual({ step: 'load', key: 'qwen3-8b' });
    expect(afterSuccess(job('skips').setup)).toEqual({ step: 'stay' });
  });

  it('offers the memory step for a start the memory check stopped, with the key of the model', () => {
    const stopped = job('failed_memory_check').setup;
    expect(failureOf(stopped)).toEqual({ part: 'start', because: 'memory_check' });
    expect(lowerMemory(stopped)).toBe('qwen3-8b');
    expect(lowerMemory(job('failed_start').setup)).toBeNull();
    expect(lowerMemory(job('failed_download').setup)).toBeNull();
    expect(failureOf(job('done').setup)).toBeNull();
  });

  it('finds the pair of a setup in the lists, and the engine it runs on', () => {
    const top = product.pairs.lists[0]?.top;
    const setup = { ...job('begin').setup, pair: top?.id ?? '' };
    expect(pairOfSetup(product, setup)?.id).toBe(top?.id);
    expect(pairOfSetup(product, job('begin').setup)).toBeNull();
    expect(engineNameOf(en, product, setup)).toBe('Strata');
    expect(engineNameOf(en, product, job('begin').setup)).toBe('Engine');
  });

  it('finds a pair of "More engines" too, so its setup is named and can be tried again', () => {
    const strata = { pairs: fixturePairs('strata'), runtimes: [] };
    const setup = { ...job('begin').setup, pair: 'gpt-oss-120b' };
    expect(pairOfSetup(strata, setup)?.backend).toBe('llama-cpp');
    expect(engineNameOf(en, strata, setup)).toBe('llama.cpp');
  });
});

describe('a cancel that asks first', () => {
  it('asks only while the model downloads and some bytes have come', () => {
    const view = (change: Partial<JobSnapshot>) => {
      const shown = job('model_running', change);
      return { kind: 'running' as const, job: shown, setup: shown.setup };
    };
    expect(partialBytes(view({}))).toBe(2_513_891_744);
    expect(partialBytes(view({ downloaded_bytes: 0 }))).toBeNull();
    // the whole file is scrapped while it is checked, so the question is asked there too, with the bytes of the file
    expect(partialBytes(view({ stage: 'verifying', downloaded_bytes: 5_027_783_488 }))).toBe(5_027_783_488);
    expect(partialBytes(view({ stage: 'verifying', downloaded_bytes: 0 }))).toBeNull();
    expect(partialBytes(view({ stage: 'installing' }))).toBeNull();
    expect(partialBytes(view({ stage: 'publishing' }))).toBeNull();
    const engine = job('begin');
    expect(partialBytes({ kind: 'running', job: engine, setup: engine.setup })).toBeNull();
    const failed = job('failed_download');
    expect(partialBytes({ kind: 'failed', job: failed, setup: failed.setup })).toBeNull();
  });
});

describe('the rows of the progress card', () => {
  const rows = (i18n: typeof en, name: string, change: Partial<JobSnapshot> = {}) => {
    const shown = job(name, change);
    return rowsOf(i18n, { job: shown, setup: shown.setup, engine: 'llama.cpp' }).map((row) => [row.part, row.name, row.status, row.words, row.percent, row.glyph]);
  };

  it('words a download with the size once, the percent and a bar, and the parts that wait', () => {
    expect(rows(en, 'model_running')).toEqual([
      ['engine', 'Engine', 'llama.cpp b11574 · installed', null, null, 'ready'],
      ['model', 'Model', `Downloading · 2.3 of 4.7${NBSP}GB · 50%`, null, 50, 'dl'],
      ['start', 'Start', 'Waits for the model', null, null, 'none'],
    ]);
    expect(rows(de, 'model_running')).toEqual([
      ['engine', 'Engine', 'llama.cpp b11574 · installiert', null, null, 'ready'],
      ['model', 'Modell', `Wird heruntergeladen · 2,3 von 4,7${NBSP}GB · 50${NBSP}%`, null, 50, 'dl'],
      ['start', 'Start', 'Wartet auf das Modell', null, null, 'none'],
    ]);
  });

  it('words the stage of a part that runs without bytes, and the beginning', () => {
    expect(rows(en, 'model_running', { stage: 'verifying', downloaded_bytes: 0 })[1]?.[2]).toBe('Checking the files');
    // The files already here are read for their digest: the bytes read so far, as a download's.
    expect(rows(en, 'model_running', { stage: 'verifying' })[1]?.[2]).toMatch(/^Checking the files · .+ of .+ · \d+/);
    expect(rows(en, 'model_running', { stage: 'publishing' })[1]?.[2]).toBe('Adding the model');
    expect(rows(en, 'model_running', { stage: 'preflight' })[1]?.[2]).toBe('Working');
    expect(rows(en, 'begin').map((row) => row[2])).toEqual(['Working', 'Waits for the engine', 'Waits for the model']);
  });

  it('words the build of an engine from source: no bytes, no percent, no bar', () => {
    const begin = job('begin');
    const shown = { ...begin, stage: 'building' as const, downloaded_bytes: 0, total_bytes: null, progress: null, setup: { ...begin.setup, engine: { state: 'running' as const } } };
    const engine = (i18n: typeof en) => rowsOf(i18n, { job: shown, setup: shown.setup, engine: 'Edge0' })[0];
    expect(engine(en)).toMatchObject({ part: 'engine', status: 'Building the engine on this PC', percent: null, glyph: 'loading' });
    expect(engine(de)?.status).toBe('Engine wird auf diesem PC gebaut');
  });

  it('words what was skipped and what was done', () => {
    expect(rows(en, 'skips').map((row) => row[2])).toEqual(['llama.cpp b11574 · already installed', 'Already on this PC', 'Not started: another model is running']);
    expect(rows(en, 'found_in_folder').map((row) => row[2])).toEqual(['llama.cpp · installed', 'Found in the models folder and added', 'Start requested']);
    expect(rows(en, 'done').map((row) => row[2])).toEqual(['llama.cpp b11574 · installed', 'Downloaded and added', 'Start requested']);
    expect(rows(de, 'skips').map((row) => row[2])).toEqual(['llama.cpp b11574 · schon installiert', 'Schon auf diesem PC', 'Nicht gestartet: Ein anderes Modell läuft']);
  });

  it('words a failure with the sentence of the part and keeps the words of the job under it', () => {
    const failed = rows(en, 'failed_download');
    expect(failed[1]).toEqual(['model', 'Model', 'The model could not be downloaded. Details are in the logs.', 'huggingface.co answered 503 (Service Unavailable)', null, 'failed']);
    // a part that never began says so, once the chain is over
    expect(failed[2]?.[2]).toBe('Not started');
    expect(rows(de, 'failed_download')[1]?.[2]).toBe('Das Modell ließ sich nicht herunterladen. Details stehen in den Logs.');
    for (const [name, sentence] of [
      ['failed_install', 'The engine could not be installed. Details are in the logs.'],
      ['failed_add_row', 'The model was downloaded but could not be added. Details are in the logs.'],
      ['failed_add_found', 'The model file was found in the models folder but could not be added. Details are in the logs.'],
      ['failed_old_catalog', 'The catalog is in an older format, which cannot say where this model runs. Nothing was downloaded. Updating the catalog with “ib migrate” fixes this, or “Choose manually” adds a model the usual way.'],
      ['failed_other_file_there', 'Another file of that name is in the models folder. Details are in the logs.'],
      ['failed_prepare', 'The model could not be prepared for the engine. Details are in the logs. Try again continues with the steps that are not done yet.'],
      ['failed_start', 'The model could not be started. Details are in the logs.'],
      ['failed_memory_check', 'The memory check stopped the start. A smaller memory (context) helps.'],
    ] as const) {
      expect(rows(en, name).find((row) => row[5] === 'failed')?.[2], name).toBe(sentence);
    }
  });

  it('says nothing was downloaded where nothing was, and that a file was found where one was, in German too', () => {
    const found = rowsOf(en, { job: job('failed_add_found'), setup: job('failed_add_found').setup, engine: 'llama.cpp' })[1];
    const older = rowsOf(de, { job: job('failed_old_catalog'), setup: job('failed_old_catalog').setup, engine: 'llama.cpp' })[1];
    expect(found?.status).not.toMatch(/downloaded/i);
    expect(older?.status).toBe(
      'Der Katalog liegt in einem älteren Format vor, das nicht sagen kann, wo dieses Modell läuft. Es wurde nichts heruntergeladen. „ib migrate“ aktualisiert den Katalog, oder „Selbst wählen“ fügt ein Modell auf dem üblichen Weg hinzu.',
    );
    expect(rowsOf(de, { job: job('failed_add_found'), setup: job('failed_add_found').setup, engine: 'llama.cpp' })[1]?.status).toBe(
      'Die Modelldatei wurde im Modellordner gefunden, ließ sich aber nicht hinzufügen. Details stehen in den Logs.',
    );
  });

  it('announces a part by its name and its state, and a part that runs as "Working" whatever its counters say', () => {
    const announced = (change: Partial<JobSnapshot>) => rowsOf(en, { job: job('model_running', change), setup: job('model_running').setup, engine: 'llama.cpp' }).map((row) => row.announce);
    expect(announced({})).toEqual(['llama.cpp b11574 · installed', 'Working', 'Waits for the model']);
    // the byte counter moved: what is announced did not
    expect(announced({ downloaded_bytes: 4_000_000_000 })).toEqual(announced({}));
    expect(rowsOf(en, { job: job('failed_download'), setup: job('failed_download').setup, engine: 'llama.cpp' }).map((row) => row.announce)[1]).toBe('The model could not be downloaded. Details are in the logs.');
  });

  it('words a cancel', () => {
    const cancelled = rows(en, 'cancelled');
    expect(cancelled[1]).toEqual(['model', 'Model', 'Cancelled', null, null, 'stopped']);
    expect(cancelled[2]?.[2]).toBe('Not started');
  });
});
