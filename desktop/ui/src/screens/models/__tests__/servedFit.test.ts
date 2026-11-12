import { describe, expect, it } from 'vitest';

import type { Dashboard, Fit as ServedFit, ModelRow } from '../../../api';
import { FitSchema } from '../../../api/schemas';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { fitOf, type Machine } from '../fit';
import { buildItems, machineOf, type ModelItem } from '../items';
import { actionOf, barLabel, verdictOf } from '../words';

// The Models page shows the daemon's verdict and the parts it served, and judges nothing of its
// own (T-09G2): every kind comes from a served `fit`, the bar from its split, and a row with no
// `fit` is `unknown`.

const GIB = 1024 ** 3;
const MACHINE: Machine = { gpuMib: 32768, budgetMib: 31744, ramBytes: 92 * GIB };

/** A catalog row with only what a case changes. */
function row(change: Partial<ModelRow>): ModelRow {
  const base = {
    key: 'x',
    display_name: 'X',
    availability: 'available',
    available: true,
    artifact_available: true,
    backend: 'llama.cpp',
    offloads_weights: false,
    vram_estimate_mib: null,
    artifact_bytes: null,
    performance_history: null,
    model_ref: null,
    fit: null,
  };
  return { ...base, ...change } as unknown as ModelRow;
}

/** What the daemon serves for a row: the verdict and the parts of its estimate. */
function served(verdict: ServedFit['verdict'], split: ServedFit['split']): ServedFit {
  return { verdict, split };
}

/** 20000 + 2048 + 2048 = 24096 MiB, all on the card. */
const RESIDENT = { weights_gpu_mib: 20000, weights_ram_mib: 0, kv_mib: 2048, projector_mib: 0, overhead_mib: 2048 };
/** 40960 + 2048 + 2048 = 45056 MiB, all of it meant for the card. */
const HUGE = { weights_gpu_mib: 40960, weights_ram_mib: 0, kv_mib: 2048, projector_mib: 0, overhead_mib: 2048 };
/** An offload: 64 GiB of weights in memory, the cache and the allowance on the card. */
const OFFLOAD = { weights_gpu_mib: null, weights_ram_mib: 65536, kv_mib: 1024, projector_mib: 0, overhead_mib: 2048 };

describe('a served verdict is drawn as it came', () => {
  it('`gpu` is the card, and the bar is the parts the daemon placed there', () => {
    const fit = fitOf(row({ fit: served('gpu', RESIDENT) }), MACHINE, false);
    expect(fit).toMatchObject({ kind: 'gpu', ramGb: 0, doesNotFit: false, overGb: null, placed: true });
    expect(fit.gpuGb).toBeCloseTo(24096 / 1024);
  });

  it('`system_memory` is the card\'s cache and allowance beside the weights memory holds', () => {
    const fit = fitOf(row({ fit: served('system_memory', OFFLOAD) }), MACHINE, false);
    expect(fit).toMatchObject({ kind: 'system', gpuGb: 3, ramGb: 64, doesNotFit: false, placed: true });
  });

  it('`does_not_fit` draws the card full to its budget, the rest in the colour of what does not fit', () => {
    const fit = fitOf(row({ fit: served('does_not_fit', HUGE) }), MACHINE, false);
    expect(fit).toMatchObject({ kind: 'too-big', gpuGb: 31, doesNotFit: true, placed: true });
    expect(fit.ramGb).toBeCloseTo(13);
    expect(fit.overGb).toBeCloseTo(13);
  });

  it('a card that publishes no budget is the capacity the card itself says', () => {
    const fit = fitOf(row({ fit: served('does_not_fit', HUGE) }), { ...MACHINE, budgetMib: null }, false);
    expect(fit).toMatchObject({ kind: 'too-big', gpuGb: 32, doesNotFit: true });
    expect(fit.overGb).toBeCloseTo(12);
  });

  it('weights past the card and the memory together say how far past', () => {
    const weights = { weights_gpu_mib: null, weights_ram_mib: 140 * 1024, kv_mib: 1024, projector_mib: 0, overhead_mib: 2048 };
    const fit = fitOf(row({ fit: served('does_not_fit', weights) }), MACHINE, false);
    expect(fit).toMatchObject({ kind: 'too-big', gpuGb: 3, ramGb: 140, doesNotFit: true });
    // 140 GiB of weights, past a 32 GiB card and 92 GiB of memory (the probe reads 91.99 GiB).
    expect(fit.overGb).toBeCloseTo(140 - 32 - 92, 0);
  });

  it('a verdict with no figure that says by how much states no amount', () => {
    const none: Machine = { gpuMib: null, budgetMib: null, ramBytes: null };
    const fit = fitOf(row({ fit: served('does_not_fit', HUGE) }), none, false);
    expect(fit).toMatchObject({ kind: 'too-big', doesNotFit: true, overGb: null });
  });

  it('a verdict with no split has no bar, and keeps the size on disk', () => {
    const fit = fitOf(row({ fit: served('gpu', null), artifact_bytes: 9 * GIB }), MACHINE, false);
    expect(fit).toMatchObject({ kind: 'gpu', gpuGb: 0, ramGb: 0, placed: false, sizeBytes: 9 * GIB });
  });
});

describe('what the daemon does not say, the window does not say', () => {
  it('`unknown` is unknown, and the parts that came with it are not drawn', () => {
    const fit = fitOf(row({ fit: served('unknown', RESIDENT), artifact_bytes: 9 * GIB }), MACHINE, false);
    expect(fit).toMatchObject({ kind: 'unknown', gpuGb: 0, ramGb: 0, placed: false, doesNotFit: false, sizeBytes: 9 * GIB });
  });

  it('a daemon with no `fit` is unknown, whatever the estimate and the card would make of it', () => {
    const small = fitOf(row({ fit: null, vram_estimate_mib: 4096, artifact_bytes: 4 * GIB }), MACHINE, false);
    expect(small).toMatchObject({ kind: 'unknown', gpuGb: 0, placed: false, sizeBytes: 4 * GIB });
    const huge = fitOf(row({ fit: null, vram_estimate_mib: 900_000 }), MACHINE, false);
    expect(huge).toMatchObject({ kind: 'unknown', doesNotFit: false, overGb: null });
  });

  it('a verdict word this build does not know reads as unknown', () => {
    expect(FitSchema.parse({ verdict: 'tight', split: null }).verdict).toBe('unknown');
    expect(FitSchema.parse({ split: null }).verdict).toBe('unknown');
  });

  it('a missing engine is said first, unless the model is too big for any engine to help', () => {
    expect(fitOf(row({ availability: 'backend-missing', fit: served('gpu', RESIDENT) }), MACHINE, false).kind).toBe('engine-missing');
    expect(fitOf(row({ availability: 'backend-missing', fit: served('unknown', null) }), MACHINE, false).kind).toBe('engine-missing');
    expect(fitOf(row({ availability: 'backend-missing', fit: served('does_not_fit', HUGE) }), MACHINE, false).kind).toBe('too-big');
  });

  it('weights that are not here are "not here" until a download is coming, then the daemon\'s word stands', () => {
    const missing = row({ availability: 'missing', artifact_available: false, fit: served('unknown', null) });
    expect(fitOf(missing, MACHINE, false).kind).toBe('not-here');
    expect(fitOf(missing, MACHINE, true).kind).toBe('unknown');
  });

  it('a remote model has nothing to fit', () => {
    expect(fitOf(row({ availability: 'remote', fit: served('gpu', RESIDENT) }), MACHINE, false).kind).toBe('remote');
  });
});

/** What a case changes of the ready scenario besides the rows: the dashboard's other parts, and whether the hardware probe is known. */
interface Setting {
  readonly dashboard?: Partial<Dashboard>;
  readonly probed?: boolean;
}

/** The ready scenario with the rows named here carrying the fit given. */
async function withFits(
  fits: Readonly<Record<string, ServedFit | null>>,
  setting: Setting = {},
): Promise<{ readonly dashboard: Dashboard; readonly items: readonly ModelItem[] }> {
  const loaded = await loadScenario('ready');
  if (loaded.dashboard === null) throw new Error('the ready scenario has a dashboard');
  const models = {
    ...loaded.dashboard.models,
    models: loaded.dashboard.models.models.map((candidate) => (candidate.key in fits ? { ...candidate, fit: fits[candidate.key] ?? null } : candidate)),
  };
  const dashboard = { ...loaded.dashboard, models, ...setting.dashboard };
  const product = setting.probed === false ? null : loaded.product;
  const live = liveStateOf({ connection: loaded.connection, dashboard, product });
  return { dashboard, items: buildItems({ dashboard, product, live }) };
}

const ITEM = 'borealis-27b';

function find(items: readonly ModelItem[], key: string): ModelItem {
  const found = items.find((item) => item.key === key);
  if (found === undefined) throw new Error(key);
  return found;
}

describe('the words of a served verdict', () => {
  it('a placed row short only of Windows commit (a fixed page file) is tight, not "does not fit", with the shared caution words', async () => {
    const tight = { ...served('system_memory', OFFLOAD), commit_tight: { needs_mib: 78592, free_mib: 76186 } };
    const { items } = await withFits({ [ITEM]: tight });
    const item = find(items, ITEM);
    expect(item.fit.kind).toBe('system');
    const en = verdictOf(item, createI18n('en'));
    expect(en.tone).toBe('tight');
    // The placement stays and the wizard's short lead follows it; the figures and the remedy are the tooltip.
    expect(en.label).toBe('Also uses system memory · Page file too small.');
    expect(en.detail).toContain('The model needs about 77 GB of it and of the system memory together, and Windows can provide 74 GB right now');
    expect(en.detail).toContain('Windows may not enlarge the page file on this PC');
    expect(en.detail).toContain('automatically manage');
    const de = verdictOf(item, createI18n('de'));
    expect(de.label).toBe('Nutzt auch Arbeitsspeicher · Auslagerungsdatei zu klein.');
    expect(de.detail).toContain('Das Modell braucht etwa 77 GB davon und vom Arbeitsspeicher zusammen, bereitstellen kann Windows gerade 74 GB');
    expect(de.detail).toContain('Windows darf die Auslagerungsdatei auf diesem PC nicht vergrößern');
    expect(`${de.label} ${de.detail ?? ''}`).not.toMatch(/commit/i);
  });

  it('a row that fits carries no caution and no tooltip of one', async () => {
    const item = find((await withFits({ [ITEM]: served('gpu', RESIDENT) })).items, ITEM);
    const en = verdictOf(item, createI18n('en'));
    expect(en).toEqual({ tone: 'good', label: 'Fits the graphics card' });
  });

  it('a placed row with a short screen reserve keeps its verdict and tone and adds the figures, and the commit caution comes first', async () => {
    const short = { ...served('gpu', RESIDENT), reserve_short: { stated_mib: 700, floor_mib: 2037 } };
    const item = find((await withFits({ [ITEM]: short })).items, ITEM);
    expect(item.fit.kind).toBe('gpu');
    const plain = verdictOf(find((await withFits({ [ITEM]: served('gpu', RESIDENT) })).items, ITEM), createI18n('en'));
    const en = verdictOf(item, createI18n('en'));
    expect(en.tone).toBe(plain.tone);
    expect(en.label).toBe(`${plain.label} · Reserve for screen and browser: 700 MiB stated, the setup uses 2,037 MiB.`);
    expect(verdictOf(item, createI18n('de')).label).toContain('700 MiB angegeben, die Einrichtung nimmt 2.037 MiB');
    const both = { ...short, commit_tight: { needs_mib: 78592, free_mib: 76186 } };
    const first = find((await withFits({ [ITEM]: both })).items, ITEM);
    expect(verdictOf(first, createI18n('en')).label).toBe('Fits the graphics card · Page file too small.');
  });

  it('`does_not_fit` says by how much, in both languages, and the bar says the same', async () => {
    const { items } = await withFits({ [ITEM]: served('does_not_fit', HUGE) });
    const item = find(items, ITEM);
    const en = createI18n('en');
    expect(verdictOf(item, en)).toEqual({ tone: 'no', label: 'Does not fit · 13 GB too much' });
    expect(verdictOf(item, createI18n('de')).label).toBe('Passt nicht · 13 GB zu viel');
    expect(barLabel(item, en)).toBe('31 GB on the graphics card, 13 GB do not fit');
    expect(item.group).toBe('attention');
  });

  it('`does_not_fit` with no figure that says by how much says only that', async () => {
    // No card figure at all: the daemon published none, the dashboard's board is absent, and the
    // hardware probe is not known either.
    const { items } = await withFits({ [ITEM]: served('does_not_fit', HUGE) }, { dashboard: { fit_machine: null, gpu: null }, probed: false });
    const item = find(items, ITEM);
    expect(item.fit.overGb).toBeNull();
    expect(verdictOf(item, createI18n('en')).label).toBe('Does not fit');
    expect(verdictOf(item, createI18n('de')).label).toBe('Passt nicht');
    expect(barLabel(item, createI18n('en'))).toBe('44\u00A0GB on the graphics card, 0\u00A0GB in memory');
  });

  it('`system_memory` and `gpu` keep their words, and the bar reads the parts', async () => {
    const { items } = await withFits({ [ITEM]: served('system_memory', OFFLOAD), 'aster-35b-a3b': served('gpu', RESIDENT) });
    const en = createI18n('en');
    expect(verdictOf(find(items, ITEM), en)).toEqual({ tone: 'half', label: 'Also uses system memory' });
    expect(barLabel(find(items, ITEM), en)).toBe('3 GB on the graphics card, 64 GB in memory');
    expect(verdictOf(find(items, 'aster-35b-a3b'), en)).toEqual({ tone: 'good', label: 'Fits the graphics card' });
  });

  it('`unknown` says the fit is not known, with the size on disk and no split', async () => {
    const { items } = await withFits({ [ITEM]: served('unknown', null) });
    const en = createI18n('en');
    const item = find(items, ITEM);
    expect(verdictOf(item, en)).toEqual({ tone: 'idle', label: 'Not judged yet' });
    expect(verdictOf(item, createI18n('de')).label).toBe('Noch nicht bewertet');
    expect(barLabel(item, en)).toContain('depends on the launch settings');
    expect(item.group).toBe('ready');
  });

  it('a daemon that serves no verdict shows no row as fitting, and nothing is judged from the estimates', async () => {
    const loaded = await loadScenario('ready');
    const keys = loaded.dashboard?.models.models.map((candidate) => candidate.key) ?? [];
    const { items } = await withFits(Object.fromEntries(keys.map((key) => [key, null])), { dashboard: { fit_machine: null } });
    const en = createI18n('en');
    for (const item of items) {
      expect(['unknown', 'engine-missing', 'not-here'], item.key).toContain(item.fit.kind);
      expect(item.fit, item.key).toMatchObject({ placed: false, gpuGb: 0, ramGb: 0, doesNotFit: false });
      if (item.fit.kind === 'unknown') expect(verdictOf(item, en).label, item.key).toBe('Not judged yet');
    }
  });

  it('a row that does not fit is still offered a load: the memory preflight decides, not the verdict', async () => {
    const { items, dashboard } = await withFits({ [ITEM]: served('does_not_fit', HUGE) });
    const live = liveStateOf({ connection: 'connected', dashboard, product: null });
    expect(actionOf(find(items, ITEM), live)).toMatchObject({ kind: 'load', blocked: false });
  });
});

describe('the card follows every poll while the list is held', () => {
  it('the same rows against a card that moved: the verdict stands, the bar and the amount move', async () => {
    const held = { [ITEM]: served('does_not_fit', HUGE) };
    const first = await withFits(held, { dashboard: { fit_machine: { gpu_budget_mib: 31744, gpu_total_mib: 32768, gpu_held_by_model_mib: 16384 } } });
    const second = await withFits(held, { dashboard: { fit_machine: { gpu_budget_mib: 29696, gpu_total_mib: 32768, gpu_held_by_model_mib: 2048 } } });
    const before = find(first.items, ITEM).fit;
    const after = find(second.items, ITEM).fit;
    expect(after.kind).toBe(before.kind);
    expect(before.gpuGb).toBeCloseTo(31);
    expect(after.gpuGb).toBeCloseTo(29);
    expect(before.overGb).toBeCloseTo(13);
    expect(after.overGb).toBeCloseTo(15);
  });

  it('the machine is the card the daemon published, then the dashboard\'s reading, then the hardware probe', async () => {
    const loaded = await loadScenario('ready');
    if (loaded.dashboard === null) throw new Error('the ready scenario has a dashboard');
    const { dashboard, product } = loaded;
    expect(machineOf(dashboard, product)).toEqual({ gpuMib: 32768, budgetMib: 31744, ramBytes: 100518592512 });
    const older = { ...dashboard, fit_machine: null };
    expect(machineOf(older, product)).toMatchObject({ gpuMib: 32768, budgetMib: null });
    expect(machineOf({ ...older, gpu: null }, product).gpuMib).toBe(32607);
    expect(machineOf({ ...older, gpu: null }, null)).toEqual({ gpuMib: null, budgetMib: null, ramBytes: null });
    const unread = { ...dashboard, fit_machine: { gpu_budget_mib: null, gpu_total_mib: null, gpu_held_by_model_mib: null } };
    expect(machineOf(unread, product)).toMatchObject({ gpuMib: 32768, budgetMib: null });
  });
});
