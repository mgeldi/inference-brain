import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { FolderRunView } from '../FolderRun';
import { cancelPhaseOf, folderAdded, folderRefusalOf } from '../folder';
import type { HuggingFace, Run } from '../useHuggingFace';
import { folderRefusalWords } from '../words';

// The setup of a model folder in view: the plan line before the chain has a progress, the setup's own
// card while it runs (the bytes of the whole folder, the engine, the checking, the adding), the end of a
// cancel, a part that failed, every refusal of the plan in both languages, and the end: added to the models.
// The jobs are the driver jobs the Rust types write for the setup of a pair (`wire/setup-progress.json`), the
// way the setup of a folder carries its progress (the chain is the same); the refusals are the `result` a
// failed job carries with its `error_code`.

const REPO = 'Edge0/Edge0-145B-NVFP4';
const en = createI18n('en');
const de = createI18n('de');
const GB = 1024 ** 3;

function driver(name: string, change: Partial<JobSnapshot> = {}): JobSnapshot {
  return { ...JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>)[name]), ...change };
}

/** A driver job that has not begun its chain: the plan step reads the folder's file list. */
const planning = (change: Partial<JobSnapshot> = {}): JobSnapshot => ({ ...driver('begin'), setup: null, stage: 'preflight', ...change });

function run(change: Partial<Run> = {}): Run {
  return { jobId: 'j1', repo: REPO, file: '', quant: null, add: { phase: 'waiting' }, cancelling: false, folder: { engine: 'edge0' }, ...change };
}

function view(job: JobSnapshot | null, language: 'en' | 'de', options: { readonly run?: Run; readonly onDone?: () => void } = {}): string {
  const hf = { job, cancelRun: () => undefined, leaveRun: () => undefined } as unknown as HuggingFace;
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <FolderRunView hf={hf} run={options.run ?? run()} engine="edge0" jobs={job === null ? [] : [job]} {...(options.onDone === undefined ? {} : { onDone: options.onDone })} />
    </I18nProvider>,
  );
}

const text = (html: string): string => html.replace(/<[^>]+>/g, ' ').replace(/[ \t\n]+/g, ' ');

describe('before the chain has a progress', () => {
  it('says the shell reads the folder\'s file list, with the way to stop it', () => {
    for (const job of [null, planning()]) {
      const english = view(job, 'en');
      expect(english).toContain('Reading the folder’s file list …');
      expect(english).toContain('Cancel download');
      expect(english).not.toContain('data-part=');
      expect(view(job, 'de')).toContain('Dateiliste des Ordners wird gelesen …');
    }
  });

  it('names the folder and its repository', () => {
    const english = view(planning(), 'en');
    expect(english).toContain('>Edge0-145B-NVFP4<');
    expect(english).toContain('>Edge0/Edge0-145B-NVFP4<');
  });

  it('shows the cancel as pressed', () => {
    expect(view(planning(), 'en', { run: run({ cancelling: true }) })).toContain('Cancelling');
  });
});

describe('while the chain runs', () => {
  it('shows the three parts of the setup with the bytes of the whole folder', () => {
    const job = driver('model_running', { downloaded_bytes: 47 * GB, total_bytes: 105 * GB, progress: 47 / 105 });
    const english = text(view(job, 'en'));
    for (const part of ['Engine', 'Model', 'Start']) expect(english).toContain(part);
    expect(english).toContain('Downloading · 47 of 105\u00a0GB · 45%');
    expect(english).toContain('Cancel download');
    // the card is the setup's own: the engine row says what is done, the start waits
    expect(english).toContain('installed');
    expect(english).toContain('Waits for the model');
    expect(text(view(job, 'de'))).toContain('Wird heruntergeladen');
  });

  it('says what a cancel deletes: the file in transfer, not the files that are whole', () => {
    const job = driver('model_running');
    expect(text(view(job, 'en'))).toContain('Cancelling deletes the file that is being downloaded. Files that are whole stay in the models folder, and a new start continues from them.');
    expect(text(view(job, 'de'))).toContain('Beim Abbrechen wird die Datei gelöscht, die gerade heruntergeladen wird. Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.');
  });

  it('names the engine of the folder in the first row, and says the build on this PC', () => {
    const building = driver('model_running', {
      stage: 'building',
      setup: { ...(driver('model_running').setup ?? (() => { throw new Error('no progress'); })()), now: 'engine', engine: { state: 'running' }, model: { state: 'waiting' }, engine_version: null },
    });
    expect(text(view(building, 'en'))).toContain('Building the engine on this PC');
  });
});

describe('when the chain was cancelled', () => {
  it('says the file in transfer was deleted and that whole files stay, and shows the parts as they stood', () => {
    const job = driver('cancelled');
    const english = text(view(job, 'en'));
    expect(english).toContain('Download cancelled');
    expect(english).toContain('The file that was being downloaded was deleted. Files that are whole stay in the models folder, and a new start continues from them.');
    expect(english).toContain('Cancelled');
    expect(english).not.toContain('Cancel download');
    expect(english).toContain('Back');
    expect(text(view(job, 'de'))).toContain('Download abgebrochen');
    expect(text(view(job, 'de'))).toContain('Die Datei, die gerade heruntergeladen wurde, wurde gelöscht. Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.');
  });

  // Only a file in transfer is deleted by a cancel: any other moment says what it did, and does not claim a download.
  const engineStep = (): JobSnapshot => {
    const setup = driver('cancelled').setup;
    if (setup === null) throw new Error('no progress');
    return driver('cancelled', { stage: 'building', setup: { ...setup, now: 'engine', engine: { state: 'cancelled' }, model: { state: 'waiting' } } });
  };

  it('says nothing was downloaded when the plan was cancelled, and claims no deleted file', () => {
    for (const job of [planning({ status: 'cancelled' }), null]) {
      if (job === null) continue;
      const english = text(view(job, 'en'));
      expect(english).toContain('Setup cancelled');
      expect(english).toContain('Nothing was downloaded.');
      expect(english).not.toContain('Download cancelled');
      expect(english).not.toContain('was deleted');
      const german = text(view(job, 'de'));
      expect(german).toContain('Einrichtung abgebrochen');
      expect(german).toContain('Es wurde nichts heruntergeladen.');
      expect(german).not.toContain('gelöscht');
    }
  });

  it('says the engine step was stopped before any model file when the engine was being installed', () => {
    const job = engineStep();
    const english = text(view(job, 'en'));
    expect(english).toContain('Setup cancelled');
    expect(english).toContain('The engine step was stopped before any model file was downloaded.');
    expect(english).not.toContain('was deleted');
    const german = text(view(job, 'de'));
    expect(german).toContain('Der Engine-Schritt wurde abgebrochen, bevor eine Modelldatei heruntergeladen wurde.');
    expect(german).not.toContain('gelöscht');
  });

  it('claims no deleted file while the files that are already here were being checked', () => {
    const job = driver('cancelled', { stage: 'verifying' });
    const english = text(view(job, 'en'));
    expect(english).toContain('Setup cancelled');
    expect(english).toContain('Files that are whole stay in the models folder, and a new start continues from them.');
    expect(english).not.toContain('was deleted');
    expect(text(view(job, 'de'))).toContain('Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.');
    expect(text(view(job, 'de'))).not.toContain('gelöscht');
  });

  it('reads the phase from the job: no progress is the plan, a waiting model the engine, a file in transfer the download', () => {
    expect(cancelPhaseOf(planning({ status: 'cancelled' }))).toBe('plan');
    expect(cancelPhaseOf(engineStep())).toBe('engine');
    expect(cancelPhaseOf(driver('cancelled'))).toBe('download');
    expect(cancelPhaseOf(driver('cancelled', { stage: 'verifying' }))).toBe('model');
  });
});

describe('when a part of the chain failed', () => {
  it('words the part, keeps the job\'s own words under it and offers the way back', () => {
    const job = driver('failed_download');
    const english = text(view(job, 'en'));
    expect(english).toContain('The folder was not set up');
    expect(english).toContain('The model could not be downloaded. Details are in the logs.');
    expect(english).toContain('huggingface.co answered 503');
    expect(english).toContain('Back');
    expect(text(view(job, 'de'))).toContain('Der Ordner wurde nicht eingerichtet');
  });

  it('does not say the folder was not set up when only its start failed: the row is added', () => {
    for (const name of ['failed_start', 'failed_memory_check']) {
      const job = driver(name);
      expect(folderAdded(job)).toBe(true);
      const english = text(view(job, 'en'));
      expect(english).toContain('The model was added but not started');
      expect(english).not.toContain('The folder was not set up');
      expect(text(view(job, 'de'))).toContain('Das Modell wurde hinzugefügt, aber nicht gestartet');
      expect(text(view(job, 'de'))).not.toContain('Der Ordner wurde nicht eingerichtet');
    }
    // a part before the row failed: nothing was added
    expect(folderAdded(driver('failed_download'))).toBe(false);
  });
});

/** A job the plan step failed: nothing of the chain has begun, and the `result` carries the code. */
const refused = (result: Record<string, unknown>): JobSnapshot => planning({ status: 'failed', error: 'the plan refused', message: 'the plan refused', result: { ok: false, error: 'the plan refused', ...result } });

const REFUSALS = [
  {
    name: 'a commit that moved',
    result: { error_code: 'folder_revision_moved' },
    en: 'The repository changed on Hugging Face since it was listed. Search again, then start the download.',
    de: 'Das Repository hat sich auf Hugging Face geändert, seit es aufgelistet wurde. Suchen Sie erneut und starten Sie den Download dann noch einmal.',
  },
  {
    name: 'a hub that names no commit',
    result: { error_code: 'no_commit' },
    en: 'Hugging Face names no commit for this repository, so its files cannot be checked.',
    de: 'Hugging Face nennt für dieses Repository keinen Commit, daher lassen sich die Dateien nicht prüfen.',
  },
  {
    name: 'a folder that lacks a file',
    result: { error_code: 'incomplete', file: 'latent_dense_q8.bin' },
    en: 'The folder lacks latent_dense_q8.bin, which Edge0 needs.',
    de: 'Im Ordner fehlt latent_dense_q8.bin; Edge0 braucht diese Datei.',
  },
  {
    name: 'a model the engine as this app sets it up does not run',
    result: { error_code: 'folder_model_unknown', name: 'edge0-999b-fp4' },
    en: 'Edge0 as this app sets it up does not run this model (edge0-999b-fp4). Nothing was downloaded.',
    de: 'Edge0 kann in der Version, die diese App einrichtet, dieses Modell nicht ausführen (edge0-999b-fp4). Es wurde nichts heruntergeladen.',
  },
  {
    name: 'a name that cannot be written as a file',
    result: { error_code: 'unsafe_name', name: 'Index.TXT' },
    en: 'Index.TXT cannot be written: its name is not one this app can write as a file, or another file of the folder has the same name in other letters. Nothing was downloaded.',
    de: 'Index.TXT lässt sich nicht schreiben: Der Name ist keiner, den diese App als Datei schreiben kann, oder eine andere Datei des Ordners heißt gleich, nur in anderer Groß- und Kleinschreibung. Es wurde nichts heruntergeladen.',
  },
  {
    name: 'a path longer than Windows opens',
    result: { error_code: 'path_too_long', chars: 281, limit: 259 },
    en: 'A file of the folder would have a path of 281 characters, and Windows opens at most 259. Put the models folder higher in the filesystem, then start again. Nothing was downloaded.',
    de: 'Eine Datei des Ordners hätte einen Pfad von 281 Zeichen, und Windows öffnet höchstens 259. Legen Sie den Modellordner weiter oben im Dateisystem ab und starten Sie dann erneut. Es wurde nichts heruntergeladen.',
  },
  {
    name: 'a file that cannot be checked',
    result: { error_code: 'file_unverifiable', file: 'tokenizer.model' },
    en: 'tokenizer.model cannot be checked: Hugging Face publishes no SHA-256 for it. Nothing was downloaded.',
    de: 'tokenizer.model lässt sich nicht prüfen: Hugging Face veröffentlicht dafür keine SHA-256-Prüfsumme. Es wurde nichts heruntergeladen.',
  },
  {
    name: 'bytes that are not what the hub lists',
    result: { error_code: 'git_object_mismatch', file: 'model.json', listed: 'a'.repeat(40), found: 'b'.repeat(40) },
    en: 'model.json did not arrive as Hugging Face lists it. Nothing was written. A damaged download or a file that changed on Hugging Face can cause this; try again later.',
    de: 'model.json ist nicht so angekommen, wie Hugging Face die Datei auflistet. Es wurde nichts geschrieben. Ursache kann ein beschädigter Download oder eine geänderte Datei sein; versuchen Sie es später erneut.',
  },
  {
    name: 'too little room',
    result: { error_code: 'folder_no_room', need: 105 * GB, free: 40 * GB },
    en: 'Not enough disk space: 105 GB still to download, 40 GB free.',
    de: 'Nicht genug Speicherplatz: 105 GB sind noch herunterzuladen, 40 GB sind frei.',
  },
] as const;

describe('a refusal of the plan', () => {
  for (const refusal of REFUSALS) {
    it(`is worded in both languages: ${refusal.name}`, () => {
      const job = refused(refusal.result);
      expect(text(view(job, 'en'))).toContain(refusal.en);
      expect(text(view(job, 'de'))).toContain(refusal.de);
      // the heading and the way back, and no card: no part has begun
      expect(text(view(job, 'en'))).toContain('The folder was not set up');
      expect(text(view(job, 'en'))).toContain('Back');
      expect(view(job, 'en')).not.toContain('data-part=');
      // the window's words stand in place of the job's own English words
      expect(text(view(job, 'en'))).not.toContain('the plan refused');
    });
  }

  it('is read from the code of the job and the figures it carries, and from nothing else', () => {
    expect(folderRefusalOf(refused({ error_code: 'folder_revision_moved' }))).toEqual({ kind: 'revisionMoved' });
    expect(folderRefusalOf(refused({ error_code: 'folder_no_commit' }))).toEqual({ kind: 'noCommit' });
    expect(folderRefusalOf(refused({ error_code: 'folder_incomplete', file: 'a.bin' }))).toEqual({ kind: 'incomplete', file: 'a.bin' });
    expect(folderRefusalOf(refused({ error_code: 'folder_no_room', need: 5, free: 2 }))).toEqual({ kind: 'noRoom', need: 5, free: 2 });
    expect(folderRefusalOf(refused({ error_code: 'unsafe_name', name: 'a b' }))).toEqual({ kind: 'unsafeName', name: 'a b' });
    expect(folderRefusalOf(refused({ error_code: 'path_too_long', chars: 300, limit: 259 }))).toEqual({ kind: 'pathTooLong', chars: 300, limit: 259 });
    expect(folderRefusalOf(refused({ error_code: 'path_too_long', chars: 300 }))).toBeNull();
    expect(folderRefusalOf(refused({ error_code: 'unsafe_name' }))).toBeNull();
    // a refusal whose figures are missing is not worded from nothing: the job's own words stand
    expect(folderRefusalOf(refused({ error_code: 'incomplete' }))).toBeNull();
    expect(folderRefusalOf(refused({ error_code: 'folder_no_room', need: 5 }))).toBeNull();
    expect(folderRefusalOf(refused({ error_code: 'model_file_here', path: '/m/a' }))).toBeNull();
    expect(folderRefusalOf({ ...refused({ error_code: 'folder_revision_moved' }), status: 'cancelled' })).toBeNull();
    expect(folderRefusalOf(planning({ status: 'failed', result: null }))).toBeNull();
    expect(text(view(refused({ error_code: 'incomplete' }), 'en'))).toContain('Details: the plan refused');
  });

  it('has the words of every refusal in the catalog of each language', () => {
    for (const i18n of [en, de]) {
      for (const refusal of REFUSALS) {
        const read = folderRefusalOf(refused(refusal.result));
        expect(read, refusal.name).not.toBeNull();
        if (read !== null) expect(folderRefusalWords(read, i18n, 'Edge0')).toBe(i18n === en ? refusal.en : refusal.de);
      }
    }
  });
});

describe('when the setup is done', () => {
  const done = run({ add: { phase: 'added', key: 'edge0-145b-nvfp4', name: 'Edge0-145B-NVFP4' } });

  it('says the model is added, as a single file does, and offers the way on', () => {
    const job = driver('done');
    const english = text(view(job, 'en', { run: done, onDone: () => undefined }));
    expect(english).toContain('Edge0-145B-NVFP4 is set up');
    expect(english).toContain('Edge0-145B-NVFP4 is added to your models.');
    expect(english).toContain('Start requested');
    expect(english).toContain('Done');
    expect(english).toContain('Back to results');
    expect(text(view(job, 'de', { run: done, onDone: () => undefined }))).toContain('Edge0-145B-NVFP4 ist zu den Modellen hinzugefügt.');
  });

  it('offers no "Done" where nothing holds the panel (the wizard takes the model on its own)', () => {
    const english = text(view(driver('done'), 'en', { run: done }));
    expect(english).not.toContain('Done');
    expect(english).toContain('Back to results');
  });

  it('says the model was not started when another one runs, and still says it is added', () => {
    const english = text(view(driver('skips'), 'en', { run: done, onDone: () => undefined }));
    expect(english).toContain('Not started: another model is running');
    expect(english).toContain('Another model is running, so it was not started. Models starts it.');
    expect(english).toContain('is added to your models.');
  });

  it('says nothing is added until the panel has read the row', () => {
    expect(text(view(driver('done'), 'en', { onDone: () => undefined }))).not.toContain('is added to your models.');
  });

  it('is a plain sentence when the end carries no progress', () => {
    expect(text(view(driver('done', { setup: null }), 'en'))).toContain('The download ended, but its result could not be read.');
  });
});
