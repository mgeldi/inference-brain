import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';

import { createFixtureApi, type FixtureApi } from '../../../api/fixtureApi';
import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { judgeStart, preflightMode, withOtherApps, OTHER_APPS_MIB } from '../../../api/fixturePreflight';
import { parseFixtureOptions } from '../../../api/fixtureOptions';
import { modelPreview } from '../../../api/fixtureModelDetail';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import type { PreflightFacts } from '../../../api/preflight';
import type { Dashboard, ProductSnapshot } from '../../../api';
import { createStore } from '../../../app/store';
import { createI18n } from '../../../i18n';
import { actionOf, runAction, runStart } from '../startFlow';
import { partsOf, situationOf } from '../situation';
import { bodyOf, titleOf, whyWords } from '../words';
import { computeWays, firstOpen, hookWay, type WhyNot } from '../ways';

const en = createI18n('en');
const de = createI18n('de');

/** The words with the no-break space between a figure and its unit read as a plain space. */
const plain = (text: string): string => text.replaceAll('\u00a0', ' ');

function facts(figures: Partial<PreflightFacts> = {}): PreflightFacts {
  return {
    model: 'aster-35b-a3b',
    estimate_mib: null,
    available_mib: null,
    weights_mib: null,
    vram_total_mib: null,
    ram_total_mib: null,
    engine_holds_mib: null,
    ...figures,
  };
}

describe('the measured situation', () => {
  it('works the shortfall out of the estimate and what is free, and the other programs out of the card', () => {
    // The mockup's own numbers in MiB: a 32 GB card, 22.7 GB free for the model, 24.6 GB needed.
    const s = situationOf(facts({ estimate_mib: 25190, available_mib: 23245, weights_mib: 16896, vram_total_mib: 32768, ram_total_mib: 94208 }));

    expect(s.otherMib).toBe(9523);
    expect(s.needMib).toBe(25190);
    expect(s.restMib).toBe(25190 - 16896);
    expect(s.shortMib).toBe(1945);
    expect(s.beyondMachine).toBe(false);
  });

  it('reads a block of the daemon (weights and totals, no estimate) as the weights against the free card', () => {
    const s = situationOf(facts({ weights_mib: 100000, available_mib: 30000, vram_total_mib: 32000, ram_total_mib: 60000, engine_holds_mib: 2000 }));

    expect(s.needMib).toBe(100000);
    expect(s.restMib).toBe(0);
    expect(s.shortMib).toBe(70000);
    expect(s.machineMib).toBe(92000);
    expect(s.beyondMachine).toBe(true);
  });

  it('says nothing it does not know: no figure is a zero', () => {
    const none = situationOf(facts());
    expect(none).toMatchObject({ cardMib: null, otherMib: null, needMib: null, shortMib: null, machineMib: null, beyondMachine: false });
    expect(partsOf(none)).toEqual([]);

    const noFree = situationOf(facts({ weights_mib: 8000, vram_total_mib: 32768 }));
    expect(noFree.shortMib).toBeNull();
    expect(noFree.otherMib).toBeNull();
  });

  it('carves what has no room out of the end of the launch, so the drawing adds up to the card and the shortfall', () => {
    const s = situationOf(facts({ estimate_mib: 25190, available_mib: 23245, weights_mib: 16896, vram_total_mib: 32768 }));
    const parts = partsOf(s);
    const drawn = (part: string) => parts.find((entry) => entry.part === part)?.drawnMib ?? 0;

    expect(parts.map((entry) => entry.part)).toEqual(['other', 'weights', 'rest', 'over']);
    expect(drawn('over')).toBe(1945);
    expect(drawn('other') + drawn('weights') + drawn('rest')).toBe(32768);
    // The legend states what each part is, not what was drawn of it.
    expect(parts.find((entry) => entry.part === 'rest')?.mib).toBe(25190 - 16896);
  });

  it('carves into the weights once the rest of the estimate is gone', () => {
    const s = situationOf(facts({ weights_mib: 30000, available_mib: 10000, vram_total_mib: 12000 }));
    const parts = partsOf(s);

    expect(parts.find((entry) => entry.part === 'weights')).toMatchObject({ mib: 30000, drawnMib: 10000 });
    expect(parts.find((entry) => entry.part === 'over')?.mib).toBe(20000);
  });
});

describe('the words of the situation', () => {
  const mockup = facts({ estimate_mib: 25190, available_mib: 23245, weights_mib: 16896, vram_total_mib: 32768, ram_total_mib: 94208 });
  const block = facts({ weights_mib: 100000, available_mib: 30000, vram_total_mib: 32000, ram_total_mib: 60000 });

  it('says what the check measured, in gigabytes, in both languages', () => {
    expect(titleOf(en, mockup, 'Borealis')).toBe('Borealis does not quite fit right now');
    expect(plain(bodyOf(en, mockup, 'Borealis'))).toBe('The memory check before the start measured: Borealis needs about 24.6 GB of GPU memory. 22.7 GB are free for it.');
    expect(plain(bodyOf(de, mockup, 'Borealis'))).toContain('24,6 GB');
    expect(plain(bodyOf(de, mockup, 'Borealis'))).toContain('22,7 GB');
  });

  it('says the machine is too small when the weights are more than the card and the system memory hold', () => {
    expect(titleOf(en, block, 'Fjord')).toBe('Fjord does not fit this PC');
    expect(plain(bodyOf(en, block, 'Fjord'))).toContain('weights of Fjord alone are 97.7 GB');
    expect(plain(bodyOf(en, block, 'Fjord'))).toContain('together');
  });

  it('says what it can when a figure is missing, and never prints a number for one that is not there', () => {
    expect(plain(bodyOf(en, facts({ weights_mib: 8192 }), 'M'))).toBe('The memory check before the start measured: M needs about 8 GB of GPU memory.');
    expect(bodyOf(en, facts({ vram_total_mib: 32768 }), 'M')).toBe('The memory check before the start found that M will not fit.');
  });

  it('gives every reason a way can be locked for its own words in English, German and the pseudo-locale', () => {
    const reasons: WhyNot[] = [
      { kind: 'library', reason: 'a library sentence' },
      { kind: 'raw', arg: '-c' },
      { kind: 'absent' },
      { kind: 'none-fits' },
      { kind: 'lift' },
      { kind: 'no-context' },
      { kind: 'too-big', machineMib: 94208 },
      { kind: 'already' },
      { kind: 'not-in-catalog' },
      { kind: 'preview', words: 'no card' },
      { kind: 'preview', words: '' },
      { kind: 'no-hook' },
      { kind: 'hooks-skip' },
    ];
    for (const language of [en, de, createI18n('xx')]) {
      for (const why of reasons) {
        const words = whyWords(language, why, 'less');
        expect(words, why.kind).not.toBe('');
        expect(words, why.kind).not.toMatch(/^preflight\./);
      }
    }
    expect(whyWords(en, { kind: 'raw', arg: '-c' }, 'less')).toContain('-c');
    // A refusal the window has no code for keeps the library's sentence, marked as its words (PL1);
    // a code it words answers in the page's own language.
    expect(whyWords(en, { kind: 'library', reason: 'a library sentence' }, 'less')).toBe('The engine says: a library sentence');
    expect(whyWords(de, { kind: 'library', reason: 'a library sentence', code: 'order_not_representable', field: 'tensor_overrides' }, 'less')).toBe(
      '`tensor_overrides` lässt sich nicht in der Reihenfolge schreiben, die seine Optionen in `args` haben (die erste Regel, die einen Tensor trifft, entscheidet): `args` bearbeiten',
    );
  });
});

describe('the fixture daemon of ?preflight=', () => {
  let ready: Scenario;
  let document: ProfilePreview;
  let dashboard: Dashboard;
  beforeEach(async () => {
    ready = await loadScenario('ready');
    if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
    document = ready.preview;
    dashboard = ready.dashboard;
  });

  const preview = (key: string, edits: readonly KnobEdit[] = [], search = ''): ProfilePreview =>
    withOtherApps(modelPreview(document, { modelKey: key, edits, product: ready.product, dashboard, search }));

  it('reads the mode from the address and takes anything else as off', () => {
    expect(preflightMode('?preflight=block')).toBe('block');
    expect(preflightMode('?scenario=ready&preflight=warn')).toBe('warn');
    expect(preflightMode('?preflight=yes')).toBe('off');
    expect(preflightMode('')).toBe('off');
  });

  it('puts another program on the card, so that the preview and the check say the same', () => {
    const card = preview('aster-35b-a3b');

    expect(card.gpu.total_mib).toBe(32768);
    expect((card.gpu.total_mib ?? 0) - (card.gpu.free_mib ?? 0) - (card.gpu.held_by_model_mib ?? 0)).toBe(OTHER_APPS_MIB);
  });

  it('refuses a start the estimate of which is more than the card has for it, and lets an override through', () => {
    const start = { action: 'start_model', model: 'aster-35b-a3b', preset: 'balanced', port: null } as const;
    const refused = judgeStart('block', preview('aster-35b-a3b'), start);

    expect(refused?.kind).toBe('refused');
    if (refused?.kind !== 'refused') return;
    expect(refused.body.error_code).toBe('preflight_blocked');
    expect(refused.body.error).toContain('cannot fit');
    expect(refused.body.preflight_facts).toMatchObject({ model: 'aster-35b-a3b', estimate_mib: 28057, weights_mib: 21913, vram_total_mib: 32768 });
    const overridden = judgeStart('block', preview('aster-35b-a3b'), { ...start, override: true });
    expect(overridden?.kind).toBe('warned');
    if (overridden?.kind === 'warned') expect(overridden.reply.preflight).toMatch(/the request overrode it$/);
  });

  it('lets a launch that fits through without a word, and warns in warn mode without refusing', () => {
    const start = { action: 'start_model', model: 'aster-35b-a3b', preset: 'balanced', port: null } as const;
    const halved = preview('aster-35b-a3b', [{ field: 'context_per_slot', value: '131072' }]);

    expect(judgeStart('block', halved, start)).toBeNull();
    expect(judgeStart('off', preview('aster-35b-a3b'), start)).toBeNull();
    expect(judgeStart('warn', preview('aster-35b-a3b'), start)?.kind).toBe('warned');
  });
});

describe('the ways out', () => {
  let document: ProfilePreview;
  let dashboard: Dashboard;
  let product: ProductSnapshot;
  beforeEach(async () => {
    const ready = await loadScenario('ready');
    if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
    document = ready.preview;
    dashboard = ready.dashboard;
    product = ready.product;
  });

  function previewer(search = '', raw: ((edits: readonly KnobEdit[]) => Partial<ProfilePreview>) | null = null) {
    const asked: KnobEdit[][] = [];
    return {
      asked,
      api: {
        preview: (modelKey: string, edits: readonly KnobEdit[]): Promise<ProfilePreview> => {
          asked.push([...edits]);
          const base = withOtherApps(modelPreview(document, { modelKey, edits, product, dashboard, search }));
          return Promise.resolve(raw === null ? base : { ...base, ...raw(edits) });
        },
      },
    };
  }

  const row = () => dashboard.models.models.find((candidate) => candidate.key === 'aster-35b-a3b') ?? null;
  const input = (key = 'aster-35b-a3b') => ({
    modelKey: key,
    facts: facts({ model: key, estimate_mib: 28057, available_mib: 26624, weights_mib: 21913, vram_total_mib: 32768, ram_total_mib: 94208 }),
    product,
    row: row(),
  });

  it('finds the largest memory below the present one that fits now, and recommends it', async () => {
    const { api } = previewer();
    const ways = await computeWays(api, input());

    expect(ways.less.state).toBe('open');
    if (ways.less.state !== 'open') return;
    // 256K needs 28057 MiB of the 26624 MiB the card has for it; 128K needs 26009 and fits.
    expect(ways.less).toMatchObject({ tokens: 131072, current: 262144 });
    expect(ways.less.spareMib).toBe(26624 - 26009);
    expect(JSON.stringify(ways.less.edit.fields)).toContain('"context":131072');
    expect(firstOpen(ways)).toBe('less');
  });

  it('asks for the largest memory first and stops at the first that fits', async () => {
    const { api, asked } = previewer();
    await computeWays(api, input());

    const contexts = asked.flatMap((edits) => edits.filter((edit) => edit.field === 'context_per_slot').map((edit) => Number(edit.value)));
    expect(contexts.slice(0, 1)).toEqual([200 * 1024]);
    expect(contexts).toContain(131072);
    expect(contexts).not.toContain(64 * 1024);
  });

  it('locks "less memory" with a reason when not even the smallest memory fits', async () => {
    const { api } = previewer('?gpu=8');
    const ways = await computeWays(api, input());

    expect(ways.less).toEqual({ state: 'locked', why: { kind: 'none-fits' } });
  });

  it('locks a way whose setting a raw argument states, with that argument, and one the engine cannot take, with its own sentence', async () => {
    const raw = previewer('', () => ({
      knobs: [
        { name: 'context_per_slot', knob: 'slots', fields: ['context'], value: '262144', source: 'raw', takes: 'n', gate: { state: 'set_by_raw', arg: '-c' } },
        { name: 'placement.mode', knob: 'placement', fields: ['mode'], value: null, source: null, takes: 'n', gate: { state: 'locked', reason: 'the engine decides', link: '' } },
      ],
    }));
    const ways = await computeWays(raw.api, input());

    expect(ways.less).toEqual({ state: 'locked', why: { kind: 'raw', arg: '-c' } });
    expect(ways.system).toEqual({ state: 'locked', why: { kind: 'library', reason: 'the engine decides' } });
  });

  it('does not rewrite raw arguments on its own: an edit that lifts them is the model page’s to decide', async () => {
    const lifting = previewer('', (edits) =>
      edits.length === 0 ? {} : { lift_required: { from: ['-c', '262144'], to: [], lifted: ['-c 262144'] } },
    );
    const ways = await computeWays(lifting.api, input());

    expect(ways.less).toEqual({ state: 'locked', why: { kind: 'lift' } });
    expect(ways.system).toEqual({ state: 'locked', why: { kind: 'lift' } });
  });

  it('offers the engine’s own placement when the machine can hold the weights, and says no when it cannot', async () => {
    const { api } = previewer();
    const open = await computeWays(api, input());
    expect(open.system.state).toBe('open');

    const tooBig = await computeWays(api, { ...input(), facts: facts({ weights_mib: 100000, available_mib: 1000, vram_total_mib: 32000, ram_total_mib: 60000 }) });
    expect(tooBig.system).toEqual({ state: 'locked', why: { kind: 'too-big', machineMib: 92000 } });
  });

  it('locks every way that needs a preview, with the shell’s words, when none can be had; the hook way is untouched', async () => {
    const api = { preview: (): Promise<ProfilePreview> => Promise.reject(new Error('This scenario has no catalog row to preview.')) };
    const ways = await computeWays(api, input());

    expect(ways.less).toEqual({ state: 'locked', why: { kind: 'preview', words: 'This scenario has no catalog row to preview.' } });
    expect(ways.system.state).toBe('locked');
    expect(ways.hook).toEqual({ state: 'locked', why: { kind: 'no-hook' } });
    expect(firstOpen(ways)).toBeNull();
  });

  it('stops asking for previews once the modal has moved on', async () => {
    const { api, asked } = previewer();
    let stale = false;
    const first = computeWays(
      { preview: (key, edits) => api.preview(key, edits).finally(() => { stale = true; }) },
      input(),
      () => stale,
    );
    await first;

    expect(asked.length).toBeLessThanOrEqual(3);
  });

  it('offers "ask the holding app" only when a hook is set up that applies to the model', () => {
    const hooked = (hooks: unknown): ProductSnapshot => ({ ...product, catalog: { ...product.catalog, settings: { pre_start_hooks: hooks } } });
    const hook = (name: string, skip: string[] = [], timeout = 15000) => ({ name, url: `http://127.0.0.1:8765/${name}`, timeout_ms: timeout, skip_models: skip });

    expect(hookWay(product, 'aster-35b-a3b')).toEqual({ state: 'locked', why: { kind: 'no-hook' } });
    expect(hookWay(null, 'aster-35b-a3b')).toEqual({ state: 'locked', why: { kind: 'no-hook' } });
    expect(hookWay(hooked([hook('comfy', ['aster-35b-a3b'])]), 'aster-35b-a3b')).toEqual({ state: 'locked', why: { kind: 'hooks-skip' } });
    expect(hookWay(hooked([hook('comfy', ['aster-35b-a3b']), hook('voice', [], 5000)]), 'aster-35b-a3b')).toEqual({
      state: 'open',
      names: ['voice'],
      waitMs: 5000,
    });
    expect(hookWay(hooked([hook('comfy'), hook('voice', [], 5000)]), 'aster-35b-a3b')).toMatchObject({ state: 'open', names: ['comfy', 'voice'], waitMs: 20000 });
  });
});

describe('a start, followed to its end', () => {
  let api: FixtureApi;
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  async function started(search: string, scenario: 'stopped-by-user' | 'ready' = 'stopped-by-user'): Promise<ReturnType<typeof createStore>> {
    vi.stubGlobal('window', { location: { search } });
    api = await createFixtureApi(parseFixtureOptions(`?scenario=${scenario}`));
    onTestFinished(() => {
      api.fixture.dispose();
    });
    const store = createStore(api);
    store.start();
    await vi.waitFor(() => {
      expect(store.getState().product).not.toBeNull();
    });
    return store;
  }

  const request = { kind: 'start', model: 'aster-35b-a3b', preset: 'balanced', port: null } as const;

  it('says what the action is: the override rides only when it is set, and a restart that overrides is a start', () => {
    expect(actionOf(request)).toEqual({ action: 'control', command: { action: 'start_model', model: 'aster-35b-a3b', preset: 'balanced', port: null } });
    expect(actionOf({ ...request, override: true })).toEqual({
      action: 'control',
      command: { action: 'start_model', model: 'aster-35b-a3b', preset: 'balanced', port: null, override: true },
    });
    expect(actionOf({ ...request, kind: 'restart' })).toEqual({ action: 'control', command: { action: 'restart' } });
    expect(actionOf({ ...request, kind: 'restart', override: true }).action).toBe('control');
    expect(JSON.stringify(actionOf({ ...request, kind: 'restart', override: true }))).toContain('"override":true');
  });

  it('keeps a settings restart bound to the same model even on a memory override', () => {
    const scoped = { ...request, kind: 'restart_if_current' as const };
    expect(actionOf(scoped)).toEqual({ action: 'control', command: { action: 'restart_if_current', model: request.model } });
    expect(actionOf({ ...scoped, override: true })).toEqual({ action: 'control', command: { action: 'restart_if_current', model: request.model, override: true } });
  });

  it('ends blocked, with the figures, when the memory check refuses; started, with the daemon’s line, when it is overridden', async () => {
    const store = await started('?preflight=block');

    const refused = await runStart(api, store, request);
    expect(refused.kind).toBe('blocked');
    if (refused.kind === 'blocked') expect(refused.block.facts).toMatchObject({ model: 'aster-35b-a3b', estimate_mib: 28057, available_mib: 26624 });

    const overridden = await runStart(api, store, { ...request, override: true });
    expect(overridden.kind).toBe('started');
    if (overridden.kind === 'started') expect(overridden.warning).toMatch(/the request overrode it$/);
  });

  it('starts with less memory once the memory is saved: the edit, then the same start', async () => {
    const store = await started('?preflight=block');
    expect((await runStart(api, store, request)).kind).toBe('blocked');

    const saved = await runAction(api, store, { action: 'edit_model', key: 'aster-35b-a3b', fields: { context: 131072 } });
    expect(saved.job?.status).toBe('succeeded');

    const again = await runStart(api, store, request);
    expect(again).toEqual({ kind: 'started', warning: null, facts: null });
  });

  it('is only a warning when the check lets the start go ahead', async () => {
    const store = await started('?preflight=warn');

    const end = await runStart(api, store, request);

    expect(end.kind).toBe('started');
    if (end.kind === 'started') expect(end.warning).toContain('may not fit');
  });

  it('keeps the words of any other refusal, and of a call the shell rejected', async () => {
    const store = await started('');
    api.fixture.refuseNext({ words: 'The GPU is lent to another app.', how: 'job' });
    expect(await runStart(api, store, request)).toEqual({ kind: 'refused', words: 'The GPU is lent to another app.', code: null, port: null });

    api.fixture.refuseNext({ words: 'The background service is busy.', how: 'rejection' });
    expect(await runStart(api, store, request)).toEqual({ kind: 'refused', words: 'The background service is busy.' });
  });

  it('reads a refusal with a structured body that is not the memory check’s as words', async () => {
    const store = await started('');
    api.fixture.refuseNext({ words: 'a switch is already running', how: 'job', result: { ok: false, error: 'a switch is already running', error_code: 'conflict' } });

    expect(await runStart(api, store, request)).toEqual({ kind: 'refused', words: 'a switch is already running', code: 'conflict', port: null });
  });

  it('keeps the code of a model that lacks a file of its folder, for the window to word', async () => {
    const store = await started('');
    api.fixture.refuseNext({ words: 'model `poly` missing PolyStrata tokenizer member: vocab.json', how: 'job', result: { error_code: 'member_missing' } });

    expect(await runStart(api, store, request)).toMatchObject({ kind: 'refused', code: 'member_missing' });
  });
});
