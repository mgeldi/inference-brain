import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n, NBSP } from '../../../i18n';
import { MIDDLE_DOT, SPACE } from '../../../lib/symbols';
import { archiveAction, archiveAllAction, downloadSource, gateOf, originFromHint, originOf, planOf, setFileAction, unarchiveAction } from '../archive';
import { buildItems, type ModelItem } from '../items';
import { countsOf, narrow } from '../list';
import { lockedOf, optionOf, optionsOf, readinessOf } from '../pick';
import { archivedDate, archivedLine, keepLines, planLines, planNothing, planSummary } from '../words';

// The model card archive: the origin a hint names (D3), the plan the dialog lists (D1), the gate of
// the menu entry, and the filter that keeps archived cards out of the normal list. Read over the
// `archived` scenario, whose catalog holds the fixture's archived cards.

const EN = createI18n('en');
const DE = createI18n('de');
const GIB = 1024 ** 3;
const DOT = `${SPACE}${MIDDLE_DOT}${SPACE}`;
const size = (i18n: typeof EN, gib: number): string => `${i18n.format.number(gib, 1)}${NBSP}GB`;

async function itemsOf(scenario: Parameters<typeof loadScenario>[0]): Promise<readonly ModelItem[]> {
  const loaded = await loadScenario(scenario);
  if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  return buildItems({ dashboard: loaded.dashboard, product: loaded.product, live });
}

const rowsOf = async (): Promise<readonly ModelItem[ 'row'][]> => {
  const loaded = await loadScenario('archived');
  return loaded.dashboard?.models.models ?? [];
};

const item = (items: readonly ModelItem[], key: string): ModelItem => {
  const found = items.find((candidate) => candidate.key === key);
  if (found === undefined) throw new Error(`no item ${key}`);
  return found;
};

describe('the origin a hint names (D3)', () => {
  it('reads a huggingface.co URL out of a note', () => {
    expect(originFromHint('From https://huggingface.co/acme-labs/Mist-7B-Q8/download · Q8_0')).toEqual({
      repo: 'acme-labs/Mist-7B-Q8',
      fromUrl: true,
    });
    expect(originFromHint('hub: huggingface.co/northwind-ai/Cedar-14B, chat template')).toEqual({
      repo: 'northwind-ai/Cedar-14B',
      fromUrl: true,
    });
  });

  it('reads a bare owner/repo when it names a GGUF repository', () => {
    expect(originFromHint('acme-labs/Isle-13B-GGUF, Q4_K_M')).toEqual({ repo: 'acme-labs/Isle-13B-GGUF', fromUrl: false });
    expect(originFromHint('weights from acme-labs/Isle-13B-GGUF (Q5_K_M), kept for reference')).toEqual({
      repo: 'acme-labs/Isle-13B-GGUF',
      fromUrl: false,
    });
  });

  it('names nothing for a hint that is not a repository', () => {
    expect(originFromHint('Synthetic model for the desktop fixtures.')).toBeNull();
    expect(originFromHint('')).toBeNull();
    // A bare pair that names no GGUF repository is a path, not a repository; `owner:port/v1` is a
    // server address, and the parser reads no repository out of either.
    expect(originFromHint('copied from files/notes on 2026-10-02')).toBeNull();
    expect(originFromHint('runs on tank:1234/v1')).toBeNull();
  });

  it('prefers the recorded source, and says so', async () => {
    const items = await itemsOf('archived');
    const iron = originOf(item(items, 'iron-9b'));
    expect(iron.kind).toBe('recorded');
    expect(iron.kind === 'recorded' ? iron.source.repo : '').toBe('acme-labs/Iron-9B-GGUF');
    expect(originOf(item(items, 'isle-13b'))).toEqual({ kind: 'proposed', repo: 'acme-labs/Isle-13B-GGUF', fromUrl: false });
    expect(originOf(item(items, 'jade-7b'))).toEqual({ kind: 'none' });
  });

  it('states the download of a recorded source: its repo, its file, its digest', async () => {
    const items = await itemsOf('archived');
    const source = originOf(item(items, 'iron-9b'));
    if (source.kind !== 'recorded') throw new Error('the fixture card records no source');
    const wanted = downloadSource(source.source);
    expect(wanted?.repo).toBe('acme-labs/Iron-9B-GGUF');
    expect(wanted?.file).toBe('iron-9b.gguf');
    expect(wanted?.sha256).toMatch(/^[0-9a-f]{64}$/);
  });
});

describe('the plan of one archive', () => {
  it('lists the row’s own file and its size, and counts it as freed', async () => {
    const items = await itemsOf('archived');
    const plan = planOf(item(items, 'kelp-9b'), await rowsOf(), '~/models');
    const kelp = Math.round(9.2 * GIB);
    expect(plan.delete).toEqual([{ path: 'kelp-9b/kelp-9b.gguf', bytes: kelp }]);
    expect(plan.keep).toEqual([]);
    expect(plan.freed).toBe(kelp);
    expect(planLines(plan, EN)).toEqual([`kelp-9b/kelp-9b.gguf${DOT}${size(EN, 9.2)}`]);
    expect(planLines(plan, DE)).toEqual([`kelp-9b/kelp-9b.gguf${DOT}${size(DE, 9.2)}`]);
    expect(planSummary(plan, EN)).toBe(`1 file${DOT}${size(EN, 9.2)}`);
    expect(planSummary(plan, DE)).toBe(`1 Datei${DOT}${size(DE, 9.2)}`);
  });

  it('keeps a file another live card uses, and names the cards (D1)', async () => {
    const items = await itemsOf('archived');
    const plan = planOf(item(items, 'lake-7b-a'), await rowsOf(), '~/models');
    expect(plan.delete).toEqual([]);
    expect(plan.freed).toBe(0);
    expect(keepLines(plan, EN)).toEqual([`lake-7b/lake-7b.gguf${DOT}${size(EN, 7.4)}${DOT}used by Lake 7B B`]);
    expect(keepLines(plan, DE)).toEqual([`lake-7b/lake-7b.gguf${DOT}${size(DE, 7.4)}${DOT}wird von Lake 7B B genutzt`]);
  });

  it('says why nothing is deleted, by the reason the plan keeps the file', async () => {
    const items = await itemsOf('archived');
    const rows = await rowsOf();
    // The shared file stays for the other card: the sentence says the file is on this PC.
    expect(planNothing(planOf(item(items, 'lake-7b-a'), rows, '~/models'), EN)).toBe('Nothing is deleted: another card uses this file, so it stays on this PC.');
    expect(planNothing(planOf(item(items, 'lake-7b-a'), rows, '~/models'), DE)).toBe('Es wird nichts gelöscht: Eine andere Karte nutzt diese Datei, sie bleibt auf diesem PC.');
    // The file outside the folder is never touched.
    expect(planNothing(planOf(item(items, 'quay-4b'), rows, '~/models'), EN)).toBe('Nothing is deleted: the file lies outside the model folder, and the archive never touches that.');
    // A file that is not here any more.
    expect(planNothing(planOf(item(items, 'gale-code-24b'), rows, '~/models'), EN)).toBe('Its file is not on this PC, so nothing is deleted.');
  });

  it('keeps a file outside the model folder, and says why', async () => {    const items = await itemsOf('archived');
    const plan = planOf(item(items, 'quay-4b'), await rowsOf(), '~/models');
    expect(keepLines(plan, EN)).toEqual([`/mnt/other/quay-4b.gguf${DOT}${size(EN, 4.1)}${DOT}outside the model folder`]);
    expect(keepLines(plan, DE)).toEqual([`/mnt/other/quay-4b.gguf${DOT}${size(DE, 4.1)}${DOT}außerhalb des Modellordners`]);
  });

  it('says a missing file is already gone, with nothing to delete', async () => {
    const items = await itemsOf('archived');
    const plan = planOf(item(items, 'gale-code-24b'), await rowsOf(), '~/models');
    expect(plan.delete).toEqual([]);
    expect(keepLines(plan, EN)).toEqual([`gale-code-24b/gale-code-24b.gguf${DOT}already gone`]);
    expect(planSummary(plan, EN)).toBe('nothing freed');
  });

  it('sends the three actions in the shape the service reads', () => {
    expect(archiveAction('kelp-9b', null)).toEqual({ action: 'archive_model', key: 'kelp-9b', source: null });
    expect(archiveAction('kelp-9b', { repo: 'acme-labs/Kelp-9B-GGUF', revision: null, files: ['kelp-9b.gguf'], sha256: [] })).toEqual({
      action: 'archive_model',
      key: 'kelp-9b',
      source: { repo: 'acme-labs/Kelp-9B-GGUF', revision: null, files: ['kelp-9b.gguf'], sha256: [] },
    });
    expect(archiveAllAction(['gale-code-24b', 'quay-4b'])).toEqual({ action: 'archive_models', keys: ['gale-code-24b', 'quay-4b'] });
    expect(unarchiveAction('jade-7b')).toEqual({ action: 'unarchive_model', key: 'jade-7b' });
    expect(setFileAction('jade-7b', '~/models/picked/picked.gguf')).toEqual({ action: 'edit_model', key: 'jade-7b', fields: { file: '~/models/picked/picked.gguf' } });
  });

  it('holds the entry back for the default, the fallback and the model that runs, with its reason', async () => {
    const items = await itemsOf('archived');
    // `aster-35b-a3b` is the catalog's default and runs, `halo-e4b` runs on the approval sidecar,
    // and `borealis-27b` is the fallback the saved catalog names. A row whose file is missing
    // (`gale-code-24b`) is archivable: that is the diagnostics' case (D2).
    expect(gateOf(item(items, 'aster-35b-a3b'), 'borealis-27b')).toEqual({ can: false, block: 'default' });
    expect(gateOf(item(items, 'halo-e4b'), 'borealis-27b')).toEqual({ can: false, block: 'running' });
    expect(gateOf(item(items, 'borealis-27b'), 'borealis-27b')).toEqual({ can: false, block: 'fallback' });
    expect(gateOf(item(items, 'gale-code-24b'), 'borealis-27b')).toEqual({ can: true });
    expect(gateOf(item(items, 'kelp-9b'), 'borealis-27b')).toEqual({ can: true });
  });
});

describe('the archived card', () => {
  it('says when its data went and what that freed, in both languages', async () => {
    const items = await itemsOf('archived');
    const english = new Intl.DateTimeFormat(EN.locale, { dateStyle: 'medium' }).format(new Date('2026-11-02T18:05:00Z'));
    const german = new Intl.DateTimeFormat(DE.locale, { dateStyle: 'medium' }).format(new Date('2026-11-02T18:05:00Z'));
    expect(archivedDate('2026-11-02T18:05:00Z', EN.locale)).toBe(english);
    expect(archivedLine(item(items, 'iron-9b'), EN)).toBe(`Archived${DOT}${english}${DOT}${size(EN, 12.8)} freed`);
    expect(archivedLine(item(items, 'iron-9b'), DE)).toBe(`Archiviert${DOT}${german}${DOT}${size(DE, 12.8)} freigegeben`);
  });

  it('names only the date when nothing was freed (the file was already gone)', async () => {
    const items = await itemsOf('archived');
    const date = archivedDate('2026-11-03T07:41:12Z', EN.locale);
    expect(archivedLine(item(items, 'jade-7b'), EN)).toBe(`Archived${DOT}${date}`);
  });
});

describe('the archived card in the start picker', () => {
  it('is not startable, is locked for a start, and says it is archived in both languages', async () => {
    const items = await itemsOf('archived');
    const iron = item(items, 'iron-9b');
    expect(readinessOf(iron, 'start')).toEqual({ ready: false, why: 'archived' });
    expect(lockedOf(readinessOf(iron, 'start'), 'start')).toBe(true);
    expect(optionOf(iron, EN, 'start').mark).toEqual({ text: 'Archived', tone: 'quiet' });
    expect(optionOf(iron, DE, 'start').mark).toEqual({ text: 'Archiviert', tone: 'quiet' });
    // A role picker does not offer it: a role that names it would start nothing.
    expect(optionsOf(items, EN, 'assign').map((option) => option.key)).not.toContain('iron-9b');
    expect(optionsOf(items, EN, 'start').map((option) => option.key)).toContain('iron-9b');
    // A live row of the same scenario is untouched by the rule.
    expect(readinessOf(item(items, 'kelp-9b'), 'start')).toEqual({ ready: true });
  });
});

describe('the Archive filter', () => {
  it('counts the archived cards apart, and keeps them out of every other count', async () => {
    const items = await itemsOf('archived');
    const counts = countsOf(items);
    expect(counts.archive).toBe(3);
    expect(counts.all).toBe(items.length - counts.archive);
    expect(narrow(items, 'archive', '').map((one) => one.key).sort()).toEqual(['iron-9b', 'jade-7b', 'slate-12b']);
  });

  it('hides an archived card from All, Ready and Needs attention', async () => {
    const items = await itemsOf('archived');
    for (const filter of ['all', 'ready', 'attention'] as const) {
      expect(narrow(items, filter, '').map((one) => one.key)).not.toContain('iron-9b');
    }
    expect(narrow(items, 'all', 'iron').map((one) => one.key)).toEqual([]);
    expect(narrow(items, 'archive', 'iron').map((one) => one.key)).toEqual(['iron-9b']);
  });

  it('leaves the other scenarios alone: no archived row, an empty Archive count', async () => {
    const items = await itemsOf('ready');
    expect(countsOf(items)).toEqual({ all: 9, ready: 6, attention: 2, archive: 0 });
  });
});
