import { describe, expect, it } from 'vitest';

import type { ModelRow, Pair, ProductSnapshot, PurposeList } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { headOf } from '../../home/headModel';
import { pairSizeWords } from '../../wizard/pairWords';
import { memoryReason } from '../../wizard/MemoryStep';
import { planOf } from '../archive';
import { cardFaultOf, faultSentence, faultWaysOf, pairForEngine, startableRows } from '../fault';
import { fitOf, type Machine } from '../fit';
import type { ModelItem } from '../items';
import { actionOf, planBody, planLines, planSummary, verdictOf } from '../words';

// The colleague's upgrade (old build -> build A, 2026-11-15): rows an older build let through that
// cannot start as they are set up. Each says why with its ways out, wherever such a row is shown.

const MACHINE: Machine = { gpuMib: 32768, budgetMib: 31744, ramBytes: 64 * 1024 ** 3 };
const IDLE = { model: null, kind: 'idle' } as unknown as Parameters<typeof actionOf>[1];

function row(change: Partial<ModelRow>): ModelRow {
  const base = { key: 'k', display_name: 'k', availability: 'available', available: true, artifact_available: true, artifact_bytes: 0, model_ref: null, fit: null, file: '' };
  return { ...base, ...change } as unknown as ModelRow;
}

function item(code: string, detail: unknown, backend: string): ModelItem {
  const served = row({ backend_kind: backend });
  const fit = fitOf(served, MACHINE, false, code, detail);
  return { key: 'k', name: 'k', archived: false, live: null, approval: false, download: null, fit, row: served } as unknown as ModelItem;
}

describe('F1: a Strata row of a file Strata does not run', () => {
  it('says so with the architecture, not "needs preparing", and offers llama.cpp and removal', () => {
    const gptOss = item('strata_cannot_run', { reason: 'architecture', architecture: 'gpt-oss' }, 'strata');
    expect(actionOf(gptOss, IDLE)).toEqual({ kind: 'fault' });
    for (const [language, words] of [
      ['de', 'Strata führt nur Qwen3.8-Flash-Next-Modelle aus'],
      ['en', 'Strata runs only Qwen3.8 Flash Next models'],
    ] as const) {
      const label = verdictOf(gptOss, createI18n(language)).label;
      expect(label).toContain(words);
      expect(label).toContain('gpt-oss');
      expect(label).toContain('llama.cpp');
      expect(label).not.toMatch(/vorbereitet|prepared/);
    }
    const fault = cardFaultOf('strata_cannot_run', { reason: 'architecture', architecture: 'gpt-oss' });
    expect(fault && faultWaysOf(fault, { llama: true, pair: false, remove: true })).toEqual(['llama', 'remove']);
    expect(fault && faultWaysOf(fault, { llama: false, pair: false, remove: false })).toEqual([]);
    // The pack path still finishes in one press.
    expect(actionOf(item('model_needs_preparing', null, 'strata'), IDLE)).toEqual({ kind: 'finish' });
  });

  it('is never offered as a pick of the setup', () => {
    const product = { catalog: { models: [{ key: 'own-gpt-oss', file_fault: 'strata_cannot_run' }, { key: 'gpt-oss-20b', file_fault: null }] } } as unknown as ProductSnapshot;
    const rows = [row({ key: 'own-gpt-oss' }), row({ key: 'gpt-oss-20b' })];
    expect(startableRows(rows, product).map((candidate) => candidate.key)).toEqual(['gpt-oss-20b']);
  });
});

describe('F2: a model folder that lacks a file', () => {
  it('names the file and offers the released model, another folder and removal', () => {
    const edge0 = item('member_missing', { member: 'experts.bin' }, 'edge0');
    expect(actionOf(edge0, IDLE)).toEqual({ kind: 'fault' });
    expect(verdictOf(edge0, createI18n('de')).label).toContain('fehlt experts.bin');
    expect(verdictOf(edge0, createI18n('en')).label).toContain('lacks experts.bin');
    const fault = cardFaultOf('member_missing', { member: 'experts.bin' });
    expect(fault && faultWaysOf(fault, { llama: true, pair: true, remove: true })).toEqual(['pair', 'folder', 'remove']);
    expect(fault && faultWaysOf(fault, { llama: true, pair: false, remove: false })).toEqual(['folder']);
    const pair = (backend: string, here: string | null) => ({ id: `${backend}-pair`, backend, already_here: here }) as unknown as Pair;
    const lists = [{ top: pair('llama-cpp', null), alternatives: [pair('edge0', 'other'), { ...pair('edge0', null), id: 'edge0-145b' }], by_engine: [] }] as unknown as PurposeList[];
    expect(pairForEngine(lists, 'edge0')?.id).toBe('edge0-145b');
    expect(pairForEngine(lists, 'vllm')).toBeNull();
  });
});

describe('F3: a default that cannot start', () => {
  it('is no start on Home: the head says why and offers the fault’s ways instead', async () => {
    const scenario = await loadScenario('stopped-by-user');
    const live = liveStateOf({ connection: scenario.connection, dashboard: scenario.dashboard, product: scenario.product });
    const key = live.model?.key ?? '';
    expect(key).not.toBe('');
    const base = scenario.product;
    const models = base.catalog.models.some((model) => model.key === key)
      ? base.catalog.models.map((model) => (model.key === key ? { ...model, file_fault: 'member_missing', fault_detail: { member: 'experts.bin' } } : model))
      : [...base.catalog.models, { ...base.catalog.models[0], key, file_fault: 'member_missing', fault_detail: { member: 'experts.bin' } }];
    const product = { ...base, catalog: { ...base.catalog, models } } as ProductSnapshot;
    for (const language of ['de', 'en'] as const) {
      const head = headOf({ live, dashboard: scenario.dashboard, product, daemonStopped: false, nowMs: 0 }, createI18n(language));
      expect(head.actions).not.toContain('start');
      expect(head.primary).toBeNull();
      expect(head.fault?.key).toBe(key);
      expect(head.secondary).toContain('experts.bin');
    }
  });
});

describe('F4: the setup’s memory step for a row that cannot start', () => {
  it('gives the card’s fault as the reason "Set up" is off, not "being added"', () => {
    const i18n = createI18n('de');
    const fault = faultSentence({ kind: 'strata', reason: 'architecture', architecture: 'gpt-oss' }, 'Strata', i18n);
    expect(memoryReason({ fault, ready: false, nofit: false }, i18n)).toBe(fault);
    expect(memoryReason({ fault: null, ready: false, nofit: false }, i18n)).toBe(i18n.t('wizard.memory.waiting'));
    expect(memoryReason({ fault: null, ready: true, nofit: true }, i18n)).toBe(i18n.t('wizard.memory.nofit'));
    expect(memoryReason({ fault: null, ready: true, nofit: false }, i18n)).toBeNull();
  });
});

describe('F5: the archive of a packed own two-shard Strata row', () => {
  it('lists both shards and the prepared folder with their sizes, and says the prepared files go', () => {
    const own = row({ key: 'ista-q2-0', file: 'C:\\own\\Q2_0-00001-of-00002.gguf', artifact_bytes: 30 });
    const archived = { key: 'ista-q2-0', name: 'ISTA Q2_0', row: own } as unknown as ModelItem;
    const files = [
      { path: 'C:\\own\\Q2_0-00001-of-00002.gguf', bytes: 10, prepared: false },
      { path: 'C:\\own\\Q2_0-00002-of-00002.gguf', bytes: 20, prepared: false },
      { path: 'C:\\models\\ista-q2-0.prepared', bytes: 1_426 * 1024 ** 2, prepared: true },
    ];
    const plan = planOf(archived, [own], 'C:\\models', files);
    expect(plan.keep.map((kept) => [kept.path, kept.bytes, kept.why])).toEqual([
      ['C:\\own\\Q2_0-00001-of-00002.gguf', 10, 'outside'],
      ['C:\\own\\Q2_0-00002-of-00002.gguf', 20, 'outside'],
    ]);
    expect(plan.delete).toEqual([{ path: 'ista-q2-0.prepared', bytes: 1_426 * 1024 ** 2, prepared: true }]);
    expect(planBody(plan)).toBe('models.archive.bodyPrepared');
    for (const language of ['de', 'en'] as const) {
      const i18n = createI18n(language);
      expect(planSummary(plan, i18n)).not.toBe(i18n.t('models.archive.nothingFreed'));
      expect(planLines(plan, i18n)[0]).toContain(i18n.t('models.archive.prepared'));
      expect(i18n.t('models.archive.bodyPrepared')).not.toMatch(/nichts gelöscht|nothing is deleted/i);
    }
    // An older service lists no files: the row's file stands for itself.
    expect(planOf(archived, [own], 'C:\\models').keep).toHaveLength(1);
  });
});

describe('F6: the list names the draft layers its size leaves out', () => {
  it('says the model and the MTP apart where the setup fetches both', () => {
    const de = createI18n('de');
    const gb = 1e9;
    expect(pairSizeWords(de, { size_bytes: 78 * gb, prepare_bytes: 4.9 * gb })).toContain('MTP');
    expect(pairSizeWords(de, { size_bytes: 78 * gb })).not.toContain('MTP');
  });
});
