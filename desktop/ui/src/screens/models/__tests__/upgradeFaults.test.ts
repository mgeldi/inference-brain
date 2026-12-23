import { describe, expect, it } from 'vitest';

import type { ModelRow, Pair, ProductSnapshot, PurposeList } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import { headOf } from '../../home/headModel';
import { pairSizeWords } from '../../wizard/pairWords';
import { memoryReason } from '../../wizard/MemoryStep';
import { planOf } from '../archive';
import { cardFaultOf, faultSentence, faultWaysOf, pairForEngine, startableRows, type CardFault, type FaultWay } from '../fault';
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

function item(code: string, detail: unknown, backend: string, faultWays: readonly FaultWay[] = []): ModelItem {
  const served = row({ backend_kind: backend });
  const fit = fitOf(served, MACHINE, false, code, detail);
  return { key: 'k', name: 'k', archived: false, live: null, approval: false, download: null, fit, row: served, faultWays } as unknown as ModelItem;
}

describe('F1: a Strata row of a file Strata does not run', () => {
  it('says so with the architecture, not "needs preparing", and offers llama.cpp and removal', () => {
    const gptOss = item('strata_cannot_run', { reason: 'architecture', architecture: 'gpt-oss' }, 'strata', ['llama', 'remove']);
    expect(actionOf(gptOss, IDLE)).toEqual({ kind: 'fault' });
    for (const [language, words] of [
      ['de', 'Strata unterstützt Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini und Qwen3.8-Flash-Next-Modelle'],
      ['en', 'Strata supports Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini and Qwen3.8 Flash Next models'],
    ] as const) {
      const label = verdictOf(gptOss, createI18n(language)).label;
      expect(label).toContain(words);
      expect(label).toContain('gpt-oss');
      expect(label).toContain('llama.cpp');
      expect(label).not.toMatch(/vorbereitet|prepared/);
    }
    const fault = cardFaultOf('strata_cannot_run', { reason: 'architecture', architecture: 'gpt-oss' });
    expect(fault && faultWaysOf(fault, { llama: true, pair: false, remove: true })).toEqual(['llama', 'remove']);
    expect(fault && faultWaysOf(fault, { llama: false, pair: false, remove: false })).toEqual(['engine']);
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

describe('N1: a fault’s sentence names exactly the ways its place shows as buttons', () => {
  const FAULTS: readonly CardFault[] = [
    { kind: 'prepare' },
    { kind: 'strata', reason: 'architecture', architecture: 'gpt-oss' },
    { kind: 'strata', reason: 'own_path', architecture: 'qwen35moe' },
    { kind: 'member', member: 'experts.bin' },
    { kind: 'member', member: null },
    { kind: 'file' },
  ];
  const WAY_KEYS = {
    finish: 'models.fault.way.finish',
    llama: 'models.fault.way.llama',
    engine: 'models.fault.way.engine',
    pair: 'models.fault.way.pair',
    folder: 'models.fault.way.folder',
    remove: 'models.fault.way.remove',
  } as const;

  it('in every combination of what the place can offer, in both languages', () => {
    for (const language of ['de', 'en'] as const) {
      const i18n = createI18n(language);
      for (const fault of FAULTS) {
        for (const llama of [true, false]) {
          for (const pair of [true, false]) {
            for (const remove of [true, false]) {
              const ways = faultWaysOf(fault, { llama, pair, remove });
              const sentence = faultSentence(fault, 'Edge0', i18n, ways).toLocaleLowerCase(i18n.locale);
              const at = `${language} ${fault.kind} llama=${String(llama)} pair=${String(pair)} remove=${String(remove)}`;
              for (const way of ways) expect(sentence, at).toContain(i18n.t(WAY_KEYS[way]).toLocaleLowerCase(i18n.locale));
              // A way the place withholds is never named.
              if (!remove) expect(sentence, at).not.toContain(i18n.t(WAY_KEYS.remove).toLocaleLowerCase(i18n.locale));
              if (!ways.includes('pair')) expect(sentence, at).not.toContain(i18n.t(WAY_KEYS.pair).toLocaleLowerCase(i18n.locale));
              if (!ways.includes('folder')) expect(sentence, at).not.toContain(i18n.t(WAY_KEYS.folder).toLocaleLowerCase(i18n.locale));
            }
          }
        }
      }
    }
  });

  it('on a PC without llama.cpp, sets llama.cpp up first instead of naming a button that is not there', () => {
    const fault: CardFault = { kind: 'strata', reason: 'architecture', architecture: 'gpt-oss' };
    expect(faultWaysOf(fault, { llama: false, pair: false, remove: true })).toEqual(['engine', 'remove']);
    expect(faultSentence(fault, 'Strata', createI18n('de'), ['engine', 'remove'])).toBe(
      'Startet nicht: Strata unterstützt Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini und Qwen3.8-Flash-Next-Modelle; diese Datei ist ein anderes Modell (gpt-oss). Unter „Engines“ llama.cpp einrichten und die Datei dann mit llama.cpp hinzufügen oder die Karte entfernen',
    );
    expect(faultSentence(fault, 'Strata', createI18n('en'), ['llama', 'remove'])).toBe(
      'Does not start: Strata supports Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini and Qwen3.8 Flash Next models; this file is another model (gpt-oss). Add it with llama.cpp or remove the card',
    );
  });

  it('on Home and the model page, where no card is removed, offers no removal in words either', () => {
    const fault: CardFault = { kind: 'member', member: 'experts.bin' };
    const ways = faultWaysOf(fault, { llama: true, pair: false, remove: false });
    expect(ways).toEqual(['folder']);
    expect(faultSentence(fault, 'Edge0', createI18n('de'), ways)).toBe('Startet so nicht: Im Modellordner für Edge0 fehlt experts.bin. Einen anderen Ordner wählen');
    expect(faultSentence(fault, 'Edge0', createI18n('en'), faultWaysOf(fault, { llama: true, pair: true, remove: true }))).toBe(
      'Does not start like this: the model folder for Edge0 lacks experts.bin. Set up the released model, choose another folder or remove the card',
    );
  });

  it('keeps the pack’s finish in one sentence, and says the reason alone where nothing is offered', () => {
    expect(faultSentence({ kind: 'prepare' }, 'Strata', createI18n('de'), ['finish'])).toBe(
      'Startet so nicht: Strata braucht das Modell vorbereitet. „Einrichtung abschließen“ bereitet es vor',
    );
    expect(faultSentence({ kind: 'member', member: 'experts.bin' }, 'Edge0', createI18n('en'))).toBe('Does not start like this: the model folder for Edge0 lacks experts.bin');
  });
});

describe('N3: a faulted default says why and offers its ways in every lifecycle state on Home', () => {
  it('in each scenario that is about a model, whatever brought the state about', async () => {
    for (const name of ['stopped-by-user', 'sleeping', 'failed', 'ready', 'loading', 'restoring', 'lease', 'daemon-gone'] as const) {
      const scenario = await loadScenario(name);
      const live = liveStateOf({ connection: scenario.connection, dashboard: scenario.dashboard, product: scenario.product });
      const models = scenario.product.catalog.models.map((model) => ({ ...model, file_fault: 'member_missing', fault_detail: { member: 'experts.bin' } }));
      const product = { ...scenario.product, catalog: { ...scenario.product.catalog, models } } as ProductSnapshot;
      const head = headOf({ live, dashboard: scenario.dashboard, product, daemonStopped: false, nowMs: 0 }, createI18n('en'));
      if (head.fault === null) {
        // Only a state about no model of the catalog has no fault to show.
        expect(live.model === null || !models.some((model) => model.key === live.model?.key), name).toBe(true);
        continue;
      }
      expect(head.secondary, name).toContain('experts.bin');
      expect(head.secondary, name).not.toContain('remove the card');
      // Where the head would start, retry or wake the model, it offers none of them.
      for (const action of ['start', 'retry', 'wake'] as const) expect(head.actions, name).not.toContain(action);
    }
  });
});
