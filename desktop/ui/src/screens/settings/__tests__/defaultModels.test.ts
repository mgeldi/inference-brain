import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { NONE, fallbackValue, modelEntries, namedModels, saveSetting } from '../defaultModels';
import { KEYS, RESTART_KEYS } from '../model';

// The three defaults of Settings → General as data: what the selects offer, what a choice sends,
// and that the words exist in both languages.

async function rows() {
  const { product } = await loadScenario('ready');
  return product.catalog.models;
}

describe('the keys the rows write', () => {
  it('are the catalog\'s own, and none of them waits for a restart: the daemon takes the catalog up when it reloads it', () => {
    expect([KEYS.defaultModel, KEYS.fallbackModel, KEYS.modelDir]).toEqual(['default_model', 'fallback_model', 'model_dir']);
    for (const key of [KEYS.defaultModel, KEYS.fallbackModel, KEYS.modelDir]) expect(RESTART_KEYS.has(key)).toBe(false);
  });
});

describe('the entries of a model select', () => {
  it('are the models by display name, in the catalog\'s order', async () => {
    const catalog = await rows();
    const entries = modelEntries(catalog, 'aster-35b-a3b');

    expect(entries).toHaveLength(catalog.length);
    expect(entries[0]).toEqual({ value: 'aster-35b-a3b', label: 'Aster 35B-A3B' });
    expect(entries.map((entry) => ('value' in entry ? entry.value : ''))).toEqual(catalog.map((row) => row.key));
  });

  it('start with "None" and a rule when the select can be left without a model', async () => {
    const catalog = await rows();
    const entries = modelEntries(catalog, null, 'None');

    expect(entries.slice(0, 2)).toEqual([{ value: NONE, label: 'None' }, { separator: true }]);
    expect(entries).toHaveLength(catalog.length + 2);
  });

  it('list a name that is no row as it stands, and a name that is a key or an alias not at all', async () => {
    const catalog = await rows();
    const [first] = catalog;
    if (first === undefined) throw new Error('the ready scenario has models');

    expect(modelEntries(catalog, 'removed-model').at(-1)).toEqual({ value: 'removed-model', label: 'removed-model' });
    expect(modelEntries(catalog, 'halo-e4b')).toHaveLength(catalog.length);
    expect(modelEntries([{ ...first, fields: { alias: 'general' } }], 'general')).toHaveLength(1);
  });

  it('use the key for a row with no display name', async () => {
    const [first] = await rows();
    if (first === undefined) throw new Error('the ready scenario has models');

    expect(modelEntries([{ ...first, display_name: '' }], null)).toEqual([{ value: first.key, label: first.key }]);
  });

  it('read the alias of a row from its catalog fields', async () => {
    const [first] = await rows();
    if (first === undefined) throw new Error('the ready scenario has models');

    expect(namedModels([{ ...first, fields: { alias: 'general' } }])).toEqual([{ key: first.key, alias: 'general' }]);
    expect(namedModels([{ ...first, fields: {} }])).toEqual([{ key: first.key, alias: null }]);
  });
});

describe('what a choice sends', () => {
  it('is save_settings with the one key', () => {
    expect(saveSetting(KEYS.defaultModel, 'halo-e4b')).toEqual({ action: 'save_settings', settings: { default_model: 'halo-e4b' } });
    expect(saveSetting(KEYS.modelDir, '/data/models')).toEqual({ action: 'save_settings', settings: { model_dir: '/data/models' } });
  });

  it('takes `fallback_model` out for "None", so the default model stands in again', () => {
    expect(fallbackValue(NONE)).toBeNull();
    expect(fallbackValue('gale-code-24b')).toBe('gale-code-24b');
    expect(saveSetting(KEYS.fallbackModel, fallbackValue(NONE))).toEqual({ action: 'save_settings', settings: { fallback_model: null } });
  });
});

describe('the words of the rows', () => {
  const en = createI18n('en');
  const de = createI18n('de');
  const KEYS_OF_ROWS = [
    'settings.general.defaultModel',
    'settings.general.defaultModelHint',
    'settings.general.fallbackModel',
    'settings.general.fallbackModelHint',
    'settings.general.fallbackNone',
    'settings.general.modelChoose',
    'settings.general.modelsFolder',
    'settings.general.modelsFolderHint',
    'settings.general.modelsFolderNone',
    'settings.general.modelsFolderChange',
    'settings.general.modelsFolderTitle',
  ] as const;

  it('are different in the two languages', () => {
    for (const key of KEYS_OF_ROWS) expect(en.t(key), key).not.toBe(de.t(key));
  });

  it('name the rows as the owner does', () => {
    expect([en.t('settings.general.defaultModel'), de.t('settings.general.defaultModel')]).toEqual(['Default model', 'Standardmodell']);
    expect([en.t('settings.general.fallbackModel'), de.t('settings.general.fallbackModel')]).toEqual(['Fallback model', 'Ersatzmodell']);
    expect([en.t('settings.general.fallbackNone'), de.t('settings.general.fallbackNone')]).toEqual(['None', 'Keins']);
    expect([en.t('settings.general.modelsFolder'), de.t('settings.general.modelsFolder')]).toEqual(['Models folder', 'Modellordner']);
    expect([en.t('settings.general.modelsFolderChange'), de.t('settings.general.modelsFolderChange')]).toEqual(['Change…', 'Ändern…']);
  });

  // F14: the two rows say exactly what the background service does with each model, out of
  // `docs/configuration.md`. The labels the English quotes are the app's English labels; the German
  // quotes its own, and says the same in its own words.
  it('say the daemon\'s meaning of the default, the fallback and the folder', () => {
    expect(en.t('settings.general.defaultModelHint')).toBe(
      'Loaded by “ib start” and when the service starts with no remembered model. The service starts empty after “Stop the service”; the first request or “Start” loads a model.',
    );
    expect(en.t('settings.general.fallbackModelHint')).toBe(
      'What “Stop model” and “Switch to the fallback model” load, and what a start that fails falls back to.',
    );
    expect(de.t('settings.general.defaultModelHint')).toContain('„ib start“');
    expect(de.t('settings.general.defaultModelHint')).toContain('„Dienst beenden“');
    expect(de.t('settings.general.defaultModelHint')).toContain('„Start“');
    expect(de.t('settings.general.fallbackModelHint')).toContain('„Modell stoppen“');
    expect(de.t('settings.general.fallbackModelHint')).toContain('„Zum Ersatzmodell wechseln“');
    expect(en.t('settings.general.modelsFolderHint')).toContain('without a full path');
    expect(de.t('settings.general.modelsFolderHint')).toContain('ohne vollständigen Pfad');
  });

  it('address nobody in German', () => {
    for (const key of KEYS_OF_ROWS) expect(de.t(key), key).not.toMatch(/\b(Sie|Ihr\w*|du|dein\w*)\b/);
  });
});
