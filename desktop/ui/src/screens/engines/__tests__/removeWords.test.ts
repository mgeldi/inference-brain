import { describe, expect, it } from 'vitest';

import type { JobSnapshot, RuntimeRegistration } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { displayNames } from '../model';
import { removalRefusal, refusalCode } from '../removalWords';
import { engineTitle } from '../words';

// EN4: the words of the remove dialog. The title doubled the engine ("Strata strata") because it
// joined the group's name with the runtime id, which is the same word for an engine of the
// configuration; the refusal listed catalog keys, which is the name of a row in a file and not the
// name a person meets on the Models screen; and a refusal the service states with a code will not
// change by asking again, so the dialog knows it by that code.

const en = createI18n('en');
const de = createI18n('de');

/** An engine of the owner's own configuration: the label is the id the catalog names it by. */
function configured(id: string, backend: string, version: string): RuntimeRegistration {
  return { id, backend, label: id, version, program: `/opt/engines/${id}/bin/server`, runtime_dir: null, ownership: 'configured', source: null, integrity: null, previous: [] };
}

/** A failed removal job that carries `result` as its structured body. */
function job(result: JobSnapshot['result']): JobSnapshot {
  return {
    id: 'job-1',
    label: 'Remove runtime strata',
    stage: 'queued',
    status: 'failed',
    progress: null,
    downloaded_bytes: 0,
    total_bytes: null,
    message: '',
    log_path: '',
    error: 'the service said something, naming a path',
    result,
    setup: null,
  };
}

describe('the_name_in_the_remove_dialog_title', () => {
  it('names the engine once when its entry carries the engine’s own name', () => {
    expect(engineTitle(configured('strata', 'strata', '0.1.55'), 'Strata', en)).toBe('Strata');
    expect(engineTitle(configured('strata', 'strata', '0.1.55'), 'Strata', de)).toBe('Strata');
    // Ignoring case is the rule: the catalog writes the id in lower case, the group names it capitalized.
    expect(engineTitle(configured('NINFER', 'ninfer', '0.7.0'), 'NInfer', en)).toBe('NInfer');
  });

  it('keeps the name of the entry where it tells the builds of a group apart', () => {
    expect(engineTitle(configured('ninfer-gsq', 'ninfer', '0.7.0'), 'NInfer', en)).toBe('NInfer ninfer-gsq');
    expect(engineTitle(configured('llama-cpp', 'llama-cpp', 'b11960'), 'llama.cpp', en)).toBe('llama.cpp llama-cpp');
  });

  it('reads as it did for a build Inference Brain installed', () => {
    const managed: RuntimeRegistration = { ...configured('llama-cpp-b11960', 'llama-cpp', 'b11960'), label: 'llama.cpp (b11960)', ownership: 'managed' };
    expect(engineTitle(managed, 'llama.cpp', en)).toBe('llama.cpp upstream');
    // An install's label that leaves only its build in brackets reads "Strata (cuda13)", once (rc16).
    const strata: RuntimeRegistration = { ...configured('strata-0.1.57', 'strata', '0.1.57'), label: 'Strata 0.1.57 (cuda13)', ownership: 'managed' };
    expect(engineTitle(strata, 'Strata', en)).toBe('Strata (cuda13)');
  });
});

describe('the_refusal_names_the_rows_by_the_name_the_window_knows', () => {
  it('words the models it names with their display names, and falls back to the key', () => {
    const names = new Map([['ember-flash', 'Ember Flash']]);
    const result = { error_code: 'runtime_in_use', models: ['ember-flash', 'gale-code-24b'], total: 2 };
    expect(removalRefusal(job(result), en, names)?.words).toBe('Models run on it: Ember Flash, gale-code-24b. Nothing was changed.');
    expect(removalRefusal(job(result), de, names)?.words).toBe('Modelle laufen darauf: Ember Flash, gale-code-24b. Nichts wurde geändert.');
  });

  it('says the count it left out after the names it mapped', () => {
    const names = new Map([['a', 'Alpha 9B'], ['b', 'Beta 9B']]);
    const result = { error_code: 'runtime_in_use', models: ['a', 'b', 'c'], total: 9 };
    expect(removalRefusal(job(result), en, names)?.words).toBe('Models run on it: Alpha 9B, Beta 9B, c and 6 more. Nothing was changed.');
  });

  it('needs no map at all, and words a refusal that names none', () => {
    const result = { error_code: 'runtime_in_use', models: ['ember-flash'], total: 1 };
    expect(removalRefusal(job(result), en)?.words).toBe('Models run on it: ember-flash. Nothing was changed.');
    expect(removalRefusal(job({ error_code: 'configured_files' }), en, new Map<string, string>())?.words).toBe(
      'The files of an engine of your configuration are yours: only the entry goes.',
    );
  });

  it('knows a standing refusal by its code, and leaves a transient failure alone', () => {
    for (const code of ['runtime_in_use', 'configured_files', 'configured_in_overlay', 'configured_shadowed', 'configured_unreadable']) {
      expect(refusalCode(job({ error_code: code })), code).toBe(code);
    }
    expect(refusalCode(job({ error_code: 'disk_full' }))).toBeNull();
    expect(refusalCode(job(null))).toBeNull();
    expect(refusalCode(job({ error_code: 'runtime_in_use', models: 'not a list' }))).toBeNull();
    expect(refusalCode({ ...job({ error_code: 'runtime_in_use', models: ['a'], total: 1 }), status: 'succeeded' })).toBeNull();
    expect(refusalCode(null)).toBeNull();
  });
});

describe('the_display_names_the_window_knows', () => {
  it('comes from the rows of the dashboard, by key', async () => {
    const { dashboard } = await loadScenario('ready');
    const known = displayNames(dashboard);
    expect(known.get('aster-35b-a3b')).toBe('Aster 35B-A3B');
    expect(known.get('gale-code-24b')).toBe('Gale Code 24B');
    expect(known.has('no-such-key')).toBe(false);
    expect(displayNames(null).size).toBe(0);
  });
});

describe('the_words_of_the_beside_offer', () => {
  it('says the tested version in both languages', () => {
    expect(en.t('engines.beside.title', { version: '0.9.2' })).toBe('Tested 0.9.2 from Inference Brain');
    expect(de.t('engines.beside.title', { version: '0.9.2' })).toBe('Getestete 0.9.2 von Inference Brain');
  });

  it('says what happens beside your own engine, in both languages', () => {
    expect(en.t('engines.beside.line', { engine: 'Strata' })).toBe(
      'Beside your own Strata: Inference Brain downloads the tested version and looks after it. Yours stays as it is; a model moves to it on its own page.',
    );
    expect(de.t('engines.beside.line', { engine: 'Strata' })).toBe(
      'Neben deiner eigenen Strata: Inference Brain lädt die getestete Version herunter und kümmert sich um sie. Deine bleibt, wie sie ist; ein Modell wechselt auf seiner eigenen Seite dorthin.',
    );
  });

  it('uses the install button that already exists', () => {
    expect(en.t('engines.action.install')).toBe('Install');
    expect(de.t('engines.action.install')).toBe('Installieren');
  });
});
