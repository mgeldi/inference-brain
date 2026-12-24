import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { playRemovalAction, withoutRemoved, type RemovalHost } from '../../../api/fixtureModelRemoval';
import type { JobSnapshot } from '../../../api/types';
import type { ScenarioName } from '../../../api/fixtureOptions';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { buildItems, type ModelItem } from '../items';
import { deletableFile, isLoaded, leavesPrepared, removeAction, removeStateOf, rolesOf } from '../remove';
import { bytesText, deleteFileText } from '../words';

// Which rows may be removed, and which can take their file with them, read over the same scenario files
// the fixture build draws.

async function itemsOf(scenario: ScenarioName): Promise<readonly ModelItem[]> {
  const loaded = await loadScenario(scenario);
  if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  return buildItems({ dashboard: loaded.dashboard, product: loaded.product, live });
}

function itemOf(items: readonly ModelItem[], key: string): ModelItem {
  const found = items.find((item) => item.key === key);
  if (found === undefined) throw new Error(`no row ${key}`);
  return found;
}

function withRow(item: ModelItem, change: Partial<ModelItem['row']>): ModelItem {
  return { ...item, row: { ...item.row, ...change } };
}

describe('a model that is loaded cannot be removed', () => {
  it('holds back the model the daemon has loaded and the one the approval sidecar runs, and no other', async () => {
    const items = await itemsOf('ready');
    expect(items.filter(isLoaded).map((item) => item.key)).toEqual(['halo-e4b', 'strata-swift-1-5-iq3-s']);
    expect(itemOf(items, 'strata-swift-1-5-iq3-s').live?.kind).toBe('ready');
    expect(itemOf(items, 'halo-e4b').approval).toBe(true);
    expect(removeStateOf(itemOf(items, 'strata-swift-1-5-iq3-s'))).toEqual({ kind: 'loaded' });
    expect(removeStateOf(itemOf(items, 'borealis-27b'))).toEqual({ kind: 'ready' });
  });

  it.each(['loading', 'restoring', 'sleeping'] as const)('also holds it back while it is %s', async (scenario) => {
    const held = (await itemsOf(scenario)).filter(isLoaded);
    expect(held).toHaveLength(1);
  });

  // A borrower holds the card and nothing of the daemon's comes back: the model its record still
  // names is not loaded (LB2).
  it.each(['stopped-by-user', 'failed', 'borrower'] as const)('lets a model go that is not loaded (%s)', async (scenario) => {
    expect((await itemsOf(scenario)).filter(isLoaded)).toEqual([]);
  });

  // The lease unloaded a model the end of the last lease brings back (`status.lease.restores`): it is
  // the daemon's and is held back, or the reload would find its file gone.
  it('holds back the model a lease restores', async () => {
    expect((await itemsOf('lease')).filter(isLoaded).map((item) => item.row.key)).toEqual(['aster-35b-a3b']);
  });

  it('holds back the model the approval sidecar runs', async () => {
    const borealis = itemOf(await itemsOf('ready'), 'borealis-27b');
    expect(isLoaded({ ...borealis, approval: true })).toBe(true);
  });
});

describe('the box that deletes the model file', () => {
  it('is offered for a row whose file is here, with the size the row has', async () => {
    const items = await itemsOf('ready');
    expect(deletableFile(itemOf(items, 'borealis-27b'))).toEqual({ bytes: 17_716_740_096, parts: 1, prepared: false });
  });

  it('is not offered for a row whose file is not on this PC', async () => {
    const items = await itemsOf('ready');
    const gale = itemOf(items, 'gale-code-24b');
    expect(gale.row.artifact_available).toBe(false);
    expect(deletableFile(gale)).toBeNull();
  });

  it('is not offered for a row that names no file, and says no size where none is served', async () => {
    const borealis = itemOf(await itemsOf('ready'), 'borealis-27b');
    expect(deletableFile(withRow(borealis, { file: '' }))).toBeNull();
    const unsized = { ...withRow(borealis, { artifact_bytes: null }), fit: { ...borealis.fit, sizeBytes: null } };
    expect(deletableFile(unsized)).toEqual({ bytes: null, parts: 1, prepared: false });
  });

  it('names every part of a split model and the prepared folder its arguments name (WIN-227)', async () => {
    const borealis = itemOf(await itemsOf('ready'), 'borealis-27b');
    const split = withRow(borealis, { file: 'org/Big-UD-IQ3_XXS-00001-of-00002.gguf', artifact_bytes: 70_700_000_000 });
    const file = deletableFile({ ...split, fit: { ...split.fit, sizeBytes: null } }, ['--pack', 'C:\\models\\Big-UD-IQ3_XXS-00001-of-00002.prepared/pack']);
    expect(file).toEqual({ bytes: 70_700_000_000, parts: 2, prepared: true });
    expect(deleteFileText(file ?? { bytes: null, parts: 1, prepared: false }, createI18n('en'))).toBe(`Also delete all 2 parts of the model file (${bytesText(70_700_000_000, createI18n('en'))})`);
    expect(deleteFileText({ bytes: null, parts: 3, prepared: false }, createI18n('de'))).toBe('Alle 3 Teile der Modelldatei auch löschen');
    expect(deletableFile(borealis, ['--threads', '6'])?.prepared).toBe(false);
  });

  it('reads as the size in the words of the language', async () => {
    const file = deletableFile(itemOf(await itemsOf('ready'), 'borealis-27b'));
    const bytes = file?.bytes ?? 0;
    expect(createI18n('en').t('models.remove.deleteFile', { size: bytesText(bytes, createI18n('en')) })).toBe('Also delete the model file (16.5 GB)');
    expect(createI18n('de').t('models.remove.deleteFile', { size: bytesText(bytes, createI18n('de')) })).toBe('Modelldatei auch löschen (16,5 GB)');
  });
});

describe('the action the dialog sends', () => {
  it('keeps the file unless the box is on', async () => {
    const borealis = itemOf(await itemsOf('ready'), 'borealis-27b');
    expect(removeAction(borealis, false)).toEqual({ action: 'remove_model', key: 'borealis-27b', delete_artifact: false });
    expect(removeAction(borealis, true)).toEqual({ action: 'remove_model', key: 'borealis-27b', delete_artifact: true });
  });

  it('never asks for a file the row does not offer', async () => {
    const gale = itemOf(await itemsOf('ready'), 'gale-code-24b');
    expect(removeAction(gale, true)).toEqual({ action: 'remove_model', key: 'gale-code-24b', delete_artifact: false });
  });
});

describe('what a model leaves behind', () => {
  const pack = ['--pack', 'C:\\models\\Gale.prepared\\pack'];

  it('offers the prepared folder of a model whose file was deleted by hand', async () => {
    const items = await itemsOf('ready');
    const gale = itemOf(items, 'gale-code-24b');
    expect(leavesPrepared(gale, pack)).toBe(true);
    expect(removeAction(gale, true, pack)).toMatchObject({ delete_artifact: true });
    expect(leavesPrepared(gale, [])).toBe(false);
    expect(leavesPrepared({ ...gale, archived: true }, pack)).toBe(false);
    expect(leavesPrepared(itemOf(items, 'borealis-27b'), pack)).toBe(false);
  });

  it('names the roles of the model, and of no other', () => {
    expect(rolesOf({ fast: { model: 'a' }, coder: { model: 'b' }, chat: { model: 'a' } }, 'a')).toEqual(['chat', 'fast']);
  });
});

describe('the words of the dialog', () => {
  it('has the title, the buttons and the reason in both languages', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    expect(en.t('models.remove.title', { model: 'Borealis 27B' })).toBe('Remove Borealis 27B?');
    expect(de.t('models.remove.title', { model: 'Borealis 27B' })).toBe('Borealis 27B entfernen?');
    expect([en.t('models.remove.confirm'), en.t('models.remove.cancel'), en.t('models.remove.action'), en.t('models.remove.reasonLoaded')]).toEqual([
      'Remove',
      'Cancel',
      'Remove…',
      'Unload it first',
    ]);
    expect([de.t('models.remove.confirm'), de.t('models.remove.cancel'), de.t('models.remove.action'), de.t('models.remove.reasonLoaded')]).toEqual([
      'Entfernen',
      'Abbrechen',
      'Entfernen…',
      'Erst entladen',
    ]);
  });
});

describe('removing the last model', () => {
  it('lists no card once the saved catalog is empty, though the daemon still serves the row it had', async () => {
    const loaded = await loadScenario('windows');
    if (loaded.dashboard === null) throw new Error('the windows scenario has a dashboard');
    let dashboard = loaded.dashboard;
    let product = loaded.product;
    const host: RemovalHost = {
      listed: () => dashboard.models.models.map((row) => row.key),
      remove: (key) => {
        dashboard = withoutRemoved(dashboard, new Set([key]));
      },
      product: () => product,
      setProduct: (next) => {
        product = next;
      },
      refusal: () => null,
      newJob: (label, status) => ({ id: `job-${label}`, label, status }) as unknown as JobSnapshot,
    };
    const items = () => buildItems({ dashboard, product, live: liveStateOf({ connection: loaded.connection, dashboard, product }) });
    const keys = items().map((item) => item.key);
    expect(keys.length).toBe(2);

    playRemovalAction(host, { action: 'remove_model', key: keys[1] ?? '', delete_artifact: false });
    expect(items().map((item) => item.key)).toEqual([keys[0]]);
    playRemovalAction(host, { action: 'remove_model', key: keys[0] ?? '', delete_artifact: false });
    // The daemon kept its last row: only the saved catalog says it went.
    expect(dashboard.models.models.map((row) => row.key)).toEqual([keys[0]]);
    expect(items()).toEqual([]);
  });
});
