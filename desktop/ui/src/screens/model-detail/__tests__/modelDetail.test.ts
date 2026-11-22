import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { argvParts } from '../../../components/domain/argvDiff';
import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { modelPreview, editModelEffect, restartedDashboard } from '../../../api/fixtureModelDetail';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import type { Dashboard, ModelRow } from '../../../api';
import { NBSP, createI18n } from '../../../i18n';
import { argsAfterLift, fieldsFor, slotFactor } from '../apply';
import { barOf } from '../bar';
import { CHOICE_FIELDS, presetOf, presetOffer, presetsUnset, thinkingOf, thinkingOffer } from '../choices';
import { ANCHORS, LADDER, LONG_LADDER, holdsOf, indexOfStop, runningContext, stopsFor, tokensOf, wordsOf } from '../context';
import { SIMPLE_CONTROLS, controlId } from '../controls';
import { PREVIEW_DEBOUNCE_MS, debounced, type Timers } from '../debounce';
import { availability, KNOB, valueOf } from '../knobs';
import { verdictWords } from '../EstimateRail';
import { needOf, planOf, railOf } from '../rail';
import { restartOf, savesConversation } from '../restart';
import { NOTHING_STAGED, changeKinds, editsOf } from '../staging';
import { settingName, whyNot, restartText } from '../words';

let ready: Scenario;
let document: ProfilePreview;
let dashboard: Dashboard;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  document = ready.preview;
  dashboard = ready.dashboard;
});

afterEach(() => {
  vi.useRealTimers();
});

function preview(modelKey: string, edits: readonly KnobEdit[] = [], search = ''): ProfilePreview {
  return modelPreview(document, { modelKey, edits, product: ready.product, dashboard, search });
}

function row(key: string): ModelRow {
  const found = dashboard.models.models.find((candidate) => candidate.key === key);
  if (found === undefined) throw new Error(`no row ${key}`);
  return found;
}

const en = createI18n('en');
const de = createI18n('de');

describe('slider_drag_uses_debounced_preview_and_commits_on_release', () => {
  function fake() {
    const waiting = new Map<number, { work: () => void; at: number }>();
    let now = 0;
    let next = 1;
    const timers: Timers = {
      set: (work, milliseconds) => {
        waiting.set(next, { work, at: now + milliseconds });
        return next++;
      },
      clear: (handle) => {
        waiting.delete(handle);
      },
    };
    const advance = (milliseconds: number): void => {
      now += milliseconds;
      for (const [handle, timer] of [...waiting]) {
        if (timer.at <= now) {
          waiting.delete(handle);
          timer.work();
        }
      }
    };
    return { timers, advance };
  }

  it('asks once for a drag that keeps moving, with the value it rested on', () => {
    const { timers, advance } = fake();
    const asked: number[] = [];
    const preview = debounced<number>((value) => asked.push(value), PREVIEW_DEBOUNCE_MS, timers);
    for (let step = 1; step <= 10; step += 1) {
      preview.ask(step);
      advance(PREVIEW_DEBOUNCE_MS / 2);
    }
    expect(asked).toEqual([]);
    advance(PREVIEW_DEBOUNCE_MS);
    expect(asked).toEqual([10]);
  });

  it('commits at once when the pointer lets go, and a flush with nothing waiting asks nothing', () => {
    const { timers, advance } = fake();
    const asked: number[] = [];
    const preview = debounced<number>((value) => asked.push(value), PREVIEW_DEBOUNCE_MS, timers);
    preview.ask(3);
    preview.flush();
    expect(asked).toEqual([3]);
    preview.flush();
    advance(PREVIEW_DEBOUNCE_MS * 2);
    expect(asked).toEqual([3]);
  });

  it('drops a waiting ask when cancelled', () => {
    const { timers, advance } = fake();
    const asked: number[] = [];
    const preview = debounced<number>((value) => asked.push(value), PREVIEW_DEBOUNCE_MS, timers);
    preview.ask(1);
    preview.cancel();
    advance(PREVIEW_DEBOUNCE_MS * 2);
    expect(asked).toEqual([]);
  });
});

describe('the memory slider', () => {
  it('has the ladder, and adds the saved and the running value when they are not on it', () => {
    expect(stopsFor([])).toEqual(LADDER);
    const stops = stopsFor([100_000, 131_072, null, 0, -4]);
    expect(stops).toContain(100_000);
    expect(stops.filter((stop) => stop === 131_072)).toHaveLength(1);
    expect([...stops].sort((a, b) => a - b)).toEqual(stops);
  });

  it('finds the stop of a value, or the nearest', () => {
    expect(indexOfStop(LADDER, 8192)).toBe(1);
    expect(indexOfStop(LADDER, 70_000)).toBe(indexOfStop(LADDER, 65_536));
  });

  it('anchors sit on stops of the ladder', () => {
    for (const anchor of ANCHORS) expect([...LADDER, ...LONG_LADDER]).toContain(anchor.tokens);
  });

  it('says what a context holds in words of the everyday', () => {
    expect(wordsOf(204_800)).toBe(154_000);
    expect(holdsOf(8192)).toBe('chat');
    expect(holdsOf(32_768)).toBe('chapter');
    expect(holdsOf(131_072)).toBe('report');
    expect(holdsOf(204_800)).toBe('book');
    expect(tokensOf('262144')).toBe(262_144);
    expect(tokensOf('auto')).toBeNull();
    expect(tokensOf(null)).toBeNull();
  });

  it('reads the memory the running launch has from its first slot, else from its launch', () => {
    expect(runningContext(dashboard, 'strata-swift-1-5-iq3-s')).toBe(32_768);
    expect(runningContext(dashboard, 'borealis-27b')).toBeNull();
    expect(runningContext(null, 'strata-swift-1-5-iq3-s')).toBeNull();
    const noSlots: Dashboard = {
      ...dashboard,
      runtime: dashboard.runtime === null ? null : { ...dashboard.runtime, slots: [], primary: { ...dashboard.runtime.primary, launch_params: { context: '131072', parallel: '2' } } },
    };
    expect(runningContext(noSlots, 'strata-swift-1-5-iq3-s')).toBe(65_536);
    if (noSlots.runtime === null) throw new Error('the runtime fixture must report its primary process');
    const full = { ...noSlots.runtime, primary: { ...noSlots.runtime.primary, args: ['--parallel', '2', '--slot-full-context'] } };
    expect(runningContext({ ...noSlots, runtime: full }, 'strata-swift-1-5-iq3-s')).toBe(131_072);
  });
});

describe('rail_matches_the_preview_numbers', () => {
  it('draws the parts of the estimate and says them in the verdict', () => {
    const shown = preview('aster-35b-a3b');
    const rail = railOf(shown);
    expect(rail.parts.weights).toBe(shown.estimate.weights_mib);
    expect(rail.parts.cache).toBe(shown.estimate.kv_mib);
    expect(rail.parts.engine).toBe(shown.estimate.engine_mib);
    expect(rail.totalMib).toBe(shown.estimate.total_mib);
    expect(rail.capacityMib).toBe(32_768);
    expect(rail.verdict.kind).toBe('fits');
    if (rail.verdict.kind === 'fits') expect(rail.verdict.spareMib).toBe(32_768 - (shown.estimate.total_mib ?? 0) - rail.otherMib);
  });

  it('follows the memory staged: the cache and the total move, the weights do not', () => {
    const small = railOf(preview('aster-35b-a3b', [{ field: KNOB.context, value: '65536' }]));
    const large = railOf(preview('aster-35b-a3b', [{ field: KNOB.context, value: '262144' }]));
    expect(small.parts.cache).toBe(1024);
    expect(large.parts.cache).toBe(4096);
    expect(small.parts.weights).toBe(large.parts.weights);
    expect((large.totalMib ?? 0) - (small.totalMib ?? 0)).toBe(3072);
  });

  it('draws the part that does not fit out of the end of the estimate and keeps the true figures', () => {
    const rail = railOf(preview('aster-35b-a3b', [], '?gpu=24'));
    expect(rail.verdict.kind).toBe('nofit');
    expect(rail.parts.over).toBeGreaterThan(0);
    const drawn = Object.values(rail.drawn).reduce((sum, part) => sum + part, 0);
    const parts = rail.parts.weights + rail.parts.cache + rail.parts.engine + rail.parts.other;
    expect(drawn).toBe(parts);
    expect(rail.drawn.over).toBe(rail.parts.over);
    expect(rail.drawn.cache).toBeLessThan(rail.parts.cache);
  });

  it('says it cannot tell when the weights are not judged, and why', () => {
    const offloaded = railOf(preview('dune-scout-17b'));
    expect(offloaded.verdict).toEqual({ kind: 'unknown', why: 'no-estimate' });
    expect(offloaded.totalMib).toBeNull();
    const none: ProfilePreview = { ...preview('aster-35b-a3b'), gpu: { total_mib: null, free_mib: null, held_by_model_mib: null }, verdict: { state: 'unknown' } };
    expect(railOf(none).verdict).toEqual({ kind: 'unknown', why: 'no-card' });
  });

  it('draws no figure for a cache the library could not size, and says it cannot tell', () => {
    // A cache type the engine's table does not name: the library answers `kv_mib: null` and no
    // total, and the rail neither guesses f16 nor draws a part.
    const unknown: ProfilePreview = {
      ...preview('aster-35b-a3b'),
      estimate: { ...preview('aster-35b-a3b').estimate, kv_mib: null, total_mib: null },
      verdict: { state: 'unknown' },
    };
    const rail = railOf(unknown);
    expect(rail.totalMib).toBeNull();
    expect(rail.parts.cache).toBe(0);
    expect(rail.verdict.kind).toBe('unknown');
  });

  it('counts what other programs hold: the card, less what is free and less what the model holds', () => {
    const shown: ProfilePreview = { ...preview('aster-35b-a3b'), gpu: { total_mib: 32_768, free_mib: 4000, held_by_model_mib: 20_000 } };
    expect(railOf(shown).otherMib).toBe(8768);
  });

  it('draws a running model without an estimate by its share of the card, in the model colour', async () => {
    // On the board of the `windows` scenario: a Strata pack keeps its experts in system memory, and
    // `nvidia-smi` under WDDM names none of its memory; the daemon attributes the share its load took.
    const windows = await loadScenario('windows');
    if (windows.preview === null || windows.dashboard === null) throw new Error('the windows scenario has no preview');
    const swift = windows.dashboard.models.models.find((candidate) => candidate.key === 'strata-swift-1-5-iq3-s');
    if (swift === undefined) throw new Error('no Swift row');
    const plan = planOf(swift);
    expect(plan).toEqual({ cardMib: 30_285, ramMib: 26_699, verdict: 'system' });
    const rail = railOf(windows.preview, { plan, card: { usedMib: 30_822, modelMib: 28_500 }, ramModelMib: 25_000, ramOwn: true, host: { totalMib: 95_846, usedMib: 37_478 } });
    expect(rail.verdict).toEqual({ kind: 'unknown', why: 'no-estimate' });
    expect(rail.plan).toEqual(plan);
    expect(rail.modelMib).toBe(28_500);
    expect(rail.parts.weights).toBe(28_500);
    expect(rail.otherMib).toBe(2_322);
    // The head figure is the use: the model's part and the other programs' part, one sum.
    expect(rail.usedMib).toBe(30_822);
    expect(rail.ram).toEqual({ totalMib: 95_846, modelMib: 25_000, otherMib: 12_478, reserveMib: 4_793 });
    // While it does not run it is drawn by its served need, against the card a switch leaves.
    const idle = railOf(windows.preview, { plan, card: null, ramModelMib: 0 });
    expect(idle.modelMib).toBe(30_285);
    expect(idle.measured).toBe(false);
    expect(idle.usedMib).toBe(30_285 + idle.otherMib);
  });

  it('draws another model’s page while a model runs by its served need, the running one not counted as other programs (WIN-291)', async () => {
    const windows = await loadScenario('windows');
    if (windows.preview === null) throw new Error('the windows scenario has no preview');
    // gpt-oss holds 11 328 MiB of a card of 32 607 that has 19 000 free: the other programs hold 2 279.
    const shown: ProfilePreview = { ...windows.preview, gpu: { total_mib: 32_607, free_mib: 19_000, held_by_model_mib: 11_328 } };
    const plan = { cardMib: 28_000, ramMib: 47_923, verdict: 'system' as const };
    const rail = railOf(shown, { plan, card: null, ramModelMib: 8_232, ramOwn: false, host: { totalMib: 95_846, usedMib: 29_000 } });
    expect(rail.modelMib).toBe(28_000);
    expect(rail.parts.weights).toBe(28_000);
    expect(rail.otherMib).toBe(2_279);
    expect(rail.usedMib).toBe(30_279);
    expect(rail.ram).toEqual({ totalMib: 95_846, modelMib: 47_923, otherMib: 29_000 - 8_232, reserveMib: 4_793 });
    const words = verdictWords(rail, de);
    expect(words.statement).toBe('Passt');
    // What stays free is the card less the head, from the figures the page says: 31,8 − 29,6.
    expect(words.meta?.replaceAll(NBSP, ' ')).toBe('27,3 GB Grafikkarte · 46,8 GB Arbeitsspeicher · 2,2 GB frei');
  });

  it('keeps the daemon\'s fit of a need placed on the card less its screen reserve, the head within the card (WIN-301)', async () => {
    const windows = await loadScenario('windows');
    if (windows.preview === null) throw new Error('the windows scenario has no preview');
    // Swift's need is placed on the card less its screen reserve of 2037 MiB; with nothing loaded
    // the desktop held 2150 MiB, and the page read 31,9 GB on a card of 31,8. Swift starts and runs
    // there: the engine takes what is left, so the page draws the head at the card and says "Passt".
    const shown: ProfilePreview = { ...windows.preview, gpu: { total_mib: 32_607, free_mib: 32_607 - 2_150, held_by_model_mib: null } };
    const plan = { cardMib: 32_607 - 2_037, ramMib: 47_964, verdict: 'gpu' as const };
    const rail = railOf(shown, { plan, card: null, ramModelMib: 0, ramOwn: false });
    expect(rail.usedMib).toBe(32_607);
    // The legend says the need the line says and the other programs as they are; only the
    // drawing is cut to the card.
    expect(rail.modelMib).toBe(32_607 - 2_037);
    expect(rail.parts.weights).toBe(32_607 - 2_037);
    expect(rail.otherMib).toBe(2_150);
    expect(rail.drawn.weights).toBe(32_607 - 2_150);
    expect(rail.drawn.other).toBe(2_150);
    // The sidebar's figure of the other programs is the one the legend says, where there is one.
    const told = railOf(shown, { plan, card: null, ramModelMib: 0, ramOwn: false, others: 2_090 });
    expect(told.otherMib).toBe(2_090);
    expect(told.modelMib).toBe(32_607 - 2_037);
    const words = verdictWords(rail, de);
    expect(words.state).toBe('ready');
    expect(words.statement).toBe('Passt');
    expect(words.meta?.replaceAll(NBSP, ' ')).toBe('29,9 GB Grafikkarte · 46,8 GB Arbeitsspeicher · 0 GB frei');
    // With the desktop inside the reserve the need fits, and what stays free is the card less the head.
    const quiet = railOf({ ...shown, gpu: { total_mib: 32_607, free_mib: 32_607 - 1_700, held_by_model_mib: null } }, { plan, card: null, ramModelMib: 0 });
    expect(verdictWords(quiet, de).meta?.replaceAll(NBSP, ' ')).toBe('29,9 GB Grafikkarte · 46,8 GB Arbeitsspeicher · 0,3 GB frei');
  });

  it('draws the running model by its share also where the preview has an estimate, as Home does (WIN-293)', () => {
    // gpt-oss on llama.cpp: its page read "17,6 · Modell 11,3 · Gedächtnis 0,8 · Engine 2,0 · Andere Apps 3,5"
    // while Home said 11,1 and 3,0. The share is the model; the estimate stays for a staged launch.
    const running: ProfilePreview = { ...preview('aster-35b-a3b'), gpu: { total_mib: 32_768, free_mib: 12_000, held_by_model_mib: 18_768 } };
    const plan = { cardMib: 20_000, ramMib: 0, verdict: 'gpu' as const };
    const rail = railOf(running, { plan, card: { usedMib: 20_768, modelMib: 18_768 }, ramModelMib: 0 });
    expect(rail.modelMib).toBe(18_768);
    expect(rail.measured).toBe(true);
    expect(rail.totalMib).toBeNull();
    expect(rail.parts).toEqual({ weights: 18_768, cache: 0, engine: 0, other: 2_000, over: 0 });
    expect(rail.usedMib).toBe(20_768);
    expect(verdictWords(rail, de).meta?.replaceAll(NBSP, ' ')).toBe('Das Modell hält gerade 18,3 GB der Grafikkarte (32 GB)');
    const staged = railOf(running, { plan: null, card: { usedMib: 20_768, modelMib: 18_768 }, ramModelMib: 0, staging: true });
    expect(staged.modelMib).toBeNull();
    expect(staged.totalMib).toBe(running.estimate.total_mib);
  });

  it('does not add the running model’s own holding to its estimate (WIN-240)', () => {
    // The running NInfer page read "41,4 GB · Modell 19,0 · Gedächtnis 0,5 · Engine 2,0 · Belegt 19,9"
    // and "Passt · 8,3 GB frei": the card's use, which is this model, was drawn beside its estimate.
    // A staged launch is the estimate, and the other programs are what the preview leaves of the card.
    const running: ProfilePreview = { ...preview('aster-35b-a3b'), gpu: { total_mib: 32_768, free_mib: 12_000, held_by_model_mib: 18_768 } };
    const rail = railOf(running, { plan: null, card: { usedMib: 20_768, modelMib: 18_768 }, ramModelMib: 0, staging: true });
    expect(rail.modelMib).toBeNull();
    expect(rail.otherMib).toBe(2000);
    expect(rail.usedMib).toBe((running.estimate.total_mib ?? 0) + 2000);
    expect(rail.usedMib).toBeLessThanOrEqual(32_768);
  });

  it('says the system memory the sidebar says, from the live host (WIN-244)', () => {
    // The Swift page read "Grau: belegt, 25,7 GB" from its preview while the sidebar said 36,6 / 93,6.
    const shown = preview('aster-35b-a3b');
    const rail = railOf(shown, { plan: null, card: null, ramModelMib: 0, host: { totalMib: 95_846, usedMib: 37_478 } });
    expect(rail.ram).toEqual({ totalMib: 95_846, modelMib: 0, otherMib: 37_478, reserveMib: 4_793 });
    // On another model's page the running model's share is not other programs: a switch gives it back.
    expect(railOf(shown, { plan: null, card: null, ramModelMib: 25_000, host: { totalMib: 95_846, usedMib: 37_478 } }).ram).toEqual({
      totalMib: 95_846,
      modelMib: 0,
      otherMib: 12_478,
      reserveMib: 4_793,
    });
  });
});

describe('the knobs a model offers', () => {
  it('llama.cpp has every knob of the Simple view; another engine has the memory and one KV type only', () => {
    const llama = preview('aster-35b-a3b');
    for (const field of CHOICE_FIELDS) expect(availability(llama, field).kind, field).toBe('editable');
    const other = preview('cinder-27b-awq');
    expect(availability(other, KNOB.context).kind).toBe('editable');
    expect(availability(other, KNOB.speculativeMode).kind).toBe('absent');
    expect(availability(other, KNOB.kvK).kind).toBe('absent');
  });

  it('reads the values the catalog row has saved', () => {
    const saved = editModelEffect(ready.product, {
      action: 'edit_model',
      key: 'aster-35b-a3b',
      fields: { profile: { kv: { k: 'q8_0', v: 'q8_0' }, speculative: { mode: 'mtp', depth: 3 }, reasoning: { mode: 'on', budget: 8192 }, vision: { projector: 'off' } } },
    });
    const shown = modelPreview(document, { modelKey: 'aster-35b-a3b', edits: [], product: saved.product, dashboard, search: '' });
    // The file of this row has the MTP head, and a compact cache with a draft of 3 is Balanced.
    expect(presetOf(shown, true)).toBe('balanced');
    expect(thinkingOf(shown)).toBe('short');
    expect(valueOf(shown, KNOB.vision)).toBe('off');
  });
});

describe('the choices', () => {
  it('a row with none of the values set has no preset, and says so apart from a custom one', () => {
    const plain = preview('aster-35b-a3b');
    expect(presetOf(plain, true)).toBeNull();
    expect(presetsUnset(plain, true)).toBe(true);
    const custom = preview('aster-35b-a3b', [{ field: KNOB.kvK, value: 'q4_0' }]);
    expect(presetOf(custom, true)).toBeNull();
    expect(presetsUnset(custom, true)).toBe(false);
  });

  it('a preset is offered only when every knob it states can take an edit, and says which cannot', () => {
    expect(presetOffer(preview('aster-35b-a3b'), 'balanced', true).ok).toBe(true);
    const offer = presetOffer(preview('cinder-27b-awq'), 'balanced', null);
    expect(offer.ok).toBe(false);
    if (!offer.ok) {
      expect(offer.why.kind).toBe('absent');
      // It names no setting: an engine that has a cache type of its own (Strata's one) is not told it has none.
      expect(whyNot(en, offer, 'preset')).toBe('The presets set the memory cache and the look-ahead together. This engine does not offer them in that form, so the presets are not available here.');
      expect(whyNot(de, offer, 'preset')).toContain('bietet sie nicht in dieser Form an');
    }
  });

  it('a raw argument holds a knob: the choice is not offered and the argument is named', () => {
    const held: ProfilePreview = {
      ...preview('aster-35b-a3b'),
      knobs: preview('aster-35b-a3b').knobs.map((knob) => (knob.name === KNOB.kvK ? { ...knob, gate: { state: 'set_by_raw' as const, arg: '-ctk' } } : knob)),
    };
    const offer = presetOffer(held, 'quality', true);
    expect(offer.ok).toBe(false);
    expect(whyNot(en, offer, 'preset')).toBe('The raw argument -ctk sets memory-cache precision. Change the arguments in Expert.');
  });

  it('a locked knob carries the library’s own reason', () => {
    const locked: ProfilePreview = {
      ...preview('aster-35b-a3b'),
      knobs: preview('aster-35b-a3b').knobs.map((knob) => (knob.name === KNOB.reasoningMode ? { ...knob, gate: { state: 'locked' as const, reason: 'the engine does not take it', link: 'raw-args' } } : knob)),
    };
    const offer = thinkingOffer(locked, 'short');
    expect(offer.ok).toBe(false);
    // A gate that carries no code of its own keeps the library's sentence, marked as its words
    // (PL1: the window never translates free text).
    expect(whyNot(en, offer, 'thinking')).toBe('The engine says: the engine does not take it');
  });

  it('names a setting in the everyday word, and a field it does not know as itself', () => {
    expect(settingName(en, 'kv.k')).toBe('memory-cache precision');
    expect(settingName(en, 'context_per_slot')).toBe('memory');
    expect(settingName(en, 'sampling.temperature')).toBe('sampling.temperature');
  });
});

describe('what is staged becomes edits', () => {
  it('only a change from what is saved is an edit', () => {
    const saved = preview('aster-35b-a3b');
    expect(editsOf(NOTHING_STAGED, saved, true)).toEqual([]);
    expect(editsOf({ ...NOTHING_STAGED, context: 262_144 }, saved, true)).toEqual([]);
    expect(editsOf({ ...NOTHING_STAGED, context: 131_072 }, saved, true)).toEqual([{ field: KNOB.context, value: '131072' }]);
  });

  it('a preset is its knobs, thinking is one or two knobs, the picture reader is no typed edit', () => {
    const saved = preview('aster-35b-a3b');
    // The file of this row has the MTP head: Speed is the compact cache and the longest draft.
    const preset = editsOf({ ...NOTHING_STAGED, preset: 'speed' }, saved, true).map((edit) => `${edit.field}=${edit.value}`);
    expect(preset).toEqual(['kv.k=q8_0', 'kv.v=q8_0', 'speculative.mode=mtp', 'speculative.depth=5']);
    // A file without the head: the same preset names the compact cache and asks for no look-ahead.
    const plain = editsOf({ ...NOTHING_STAGED, preset: 'speed' }, preview('dune-scout-17b'), false).map((edit) => `${edit.field}=${edit.value}`);
    expect(plain).toEqual(['kv.k=q8_0', 'kv.v=q8_0', 'speculative.mode=off']);
    // The images switch is one action of its own (`set_vision`), never a knob of the profile.
    expect(editsOf({ ...NOTHING_STAGED, vision: false }, saved, true)).toEqual([]);
    expect(changeKinds([], { ...NOTHING_STAGED, vision: false })).toEqual(['vision']);
    expect(editsOf({ ...NOTHING_STAGED, thinking: 'short' }, saved, true).map((edit) => edit.field)).toEqual([KNOB.reasoningMode, KNOB.reasoningBudget]);
  });

  it('a choice the engine cannot take stages nothing', () => {
    expect(editsOf({ ...NOTHING_STAGED, preset: 'balanced' }, preview('cinder-27b-awq'), null)).toEqual([]);
  });

  it('lists the kinds of change in the order of the page, each once', () => {
    const saved = preview('aster-35b-a3b');
    const edits = editsOf({ ...NOTHING_STAGED, thinking: 'off', preset: 'quality', context: 65_536, placeRest: true }, saved, true);
    expect(changeKinds(edits)).toEqual(['context', 'preset', 'thinking', 'placement']);
  });
});

describe('nofit_disables_apply_and_names_why', () => {
  const base = { running: true, changes: [{ kind: 'context' as const, from: '256K', to: '128K', preset: null, thinking: null, vision: null }], phase: { kind: 'idle' as const }, restart: { kind: 'known' as const, ms: 8000 }, savesConversation: true, engine: 'llama.cpp' };

  it('turns the line into the reason and takes the primary action away', () => {
    const bar = barOf(en, { ...base, nofit: true });
    expect(bar.tone).toBe('nofit');
    expect(bar.canApply).toBe(false);
    expect(bar.lead).toBe('Does not fit on the GPU.');
    expect(bar.rest).toBe('Lower the memory or move parts to system memory.');
    expect(barOf(de, { ...base, nofit: true }).lead).toBe('Passt nicht auf die Grafikkarte.');
  });

  it('a pending change names what changes and what the restart costs', () => {
    const bar = barOf(en, { ...base, nofit: false });
    expect(bar.canApply).toBe(true);
    expect(bar.lead).toBe('Memory 256K → 128K');
    expect(bar.rest).toBe('restart about 8 s · memory is saved first');
    expect(bar.applyLabel).toBe('apply');
  });

  it('a model that does not run is saved, not restarted', () => {
    const bar = barOf(en, { ...base, running: false, restart: { kind: 'next-start' }, nofit: false });
    expect(bar.applyLabel).toBe('save');
    expect(bar.rest).toBe('used at the next start of this model');
  });

  it('a refusal says its words and leaves apply possible; a refused restart says it was saved', () => {
    const refused = barOf(en, { ...base, nofit: false, phase: { kind: 'save-failed', words: 'the catalog is read-only' } });
    expect(refused.tone).toBe('failed');
    expect(refused.rest).toBe('The settings were not saved: the catalog is read-only');
    expect(refused.canApply).toBe(true);
    const restart = barOf(en, { ...base, changes: [], nofit: false, phase: { kind: 'restart-failed', words: 'the GPU is lent' } });
    expect(restart.rest).toBe('Saved, but the restart did not happen: the GPU is lent');
    expect(restart.canApply).toBe(false);
  });

  it('a clean page says so, by whether the model runs', () => {
    expect(barOf(en, { ...base, changes: [], nofit: false }).rest).toBe('Running with these settings');
    expect(barOf(en, { ...base, changes: [], running: false, nofit: false }).rest).toBe('Nothing changed');
  });
});

describe('restart_estimate_text_comes_from_the_daemon_not_a_constant', () => {
  function withReady(readyMs: number | null): Dashboard {
    const startup = dashboard.status.startup;
    return { ...dashboard, status: { ...dashboard.status, startup: startup === null ? null : { ...startup, ready_ms: readyMs } } };
  }

  it('saves for next start when another client is already switching away from the edited model', () => {
    const switching = {
      ...dashboard.status,
      transition: { generation: 77, state: 'running' as const, phase: 'stopping' as const, requested_model: 'borealis-27b', active_model: dashboard.status.model, error: null, action: 'switch' },
    };
    expect(restartOf({ status: switching }, 'strata-swift-1-5-iq3-s')).toEqual({ kind: 'next-start' });
  });

  it('is how long the last start of the launch took to be ready', () => {
    expect(restartOf(withReady(8000), 'strata-swift-1-5-iq3-s')).toEqual({ kind: 'known', ms: 8000 });
    expect(restartOf(withReady(35_000), 'strata-swift-1-5-iq3-s')).toEqual({ kind: 'known', ms: 35_000 });
    expect(restartText(en, restartOf(withReady(35_000), 'strata-swift-1-5-iq3-s'), true)).toContain('35 s');
    expect(restartText(en, restartOf(withReady(8000), 'strata-swift-1-5-iq3-s'), true)).toContain('8 s');
    expect(restartText(de, restartOf(withReady(8000), 'strata-swift-1-5-iq3-s'), true)).toContain('8 s');
  });

  it('says it cannot tell when the daemon has not said, and has none for a model that does not run', () => {
    expect(restartOf(withReady(null), 'strata-swift-1-5-iq3-s')).toEqual({ kind: 'unknown' });
    expect(restartText(en, { kind: 'unknown' }, false)).toBe('restart time not known yet');
    expect(restartOf(dashboard, 'borealis-27b')).toEqual({ kind: 'next-start' });
    expect(restartOf(null, 'strata-swift-1-5-iq3-s')).toEqual({ kind: 'next-start' });
  });

  it('says the memory is saved first only when the catalog saves it', () => {
    expect(savesConversation(ready.product)).toBe(true);
    const off = { ...ready.product, catalog: { ...ready.product.catalog, settings: { prompt_cache: false } } };
    expect(savesConversation(off)).toBe(false);
    expect(restartText(en, { kind: 'known', ms: 8000 }, false)).not.toContain('saved');
  });
});

describe('what apply writes', () => {
  let rowOf: ModelRow;
  const catalog = { fields: {}, context: 262_144 };
  beforeEach(() => {
    rowOf = row('aster-35b-a3b');
  });

  it('writes the memory into the row’s own `context`, over its slots', () => {
    expect(fieldsFor({ row: rowOf, catalog, edits: [{ field: KNOB.context, value: '131072' }], lift: null })).toEqual({ context: 131_072 });
    expect(slotFactor({ slot_policy: 'split_evenly', effective_slots: 4 })).toBe(4);
    expect(slotFactor({ slot_policy: 'shared_pool', effective_slots: 4 })).toBe(1);
    expect(fieldsFor({ row: { ...rowOf, slot_policy: 'split_evenly', effective_slots: 2 }, catalog, edits: [{ field: KNOB.context, value: '65536' }], lift: null })).toEqual({ context: 131_072 });
  });

  it('writes a row that states `context_per_slot` there, and keeps the rest of its profile', () => {
    const fields = fieldsFor({
      row: rowOf,
      catalog: { fields: { profile: { context_per_slot: 262_144, slots: 1, kv: 'q8_0' } }, context: 0 },
      edits: [{ field: KNOB.context, value: '131072' }, { field: KNOB.kvK, value: 'f16' }, { field: KNOB.speculativeDepth, value: '5' }],
      lift: null,
    });
    expect(fields).toEqual({ profile: { context_per_slot: 131_072, slots: 1, kv: { k: 'f16', v: 'q8_0' }, speculative: { depth: 5 } } });
  });

  it('saves the previewed total for a legacy row when its slot count changes with the memory', () => {
    const edits = [{ field: KNOB.context, value: '131072' }, { field: 'slots', value: '2' }];
    const fields = fieldsFor({ row: rowOf, catalog, edits, lift: null, catalogContext: 262_144 });
    expect(fields).toEqual({ context: 262_144, profile: { slots: 2 } });
  });

  it('writes counts as numbers and words as words', () => {
    const fields = fieldsFor({
      row: rowOf,
      catalog,
      edits: [{ field: KNOB.reasoningMode, value: 'on' }, { field: KNOB.reasoningBudget, value: '8192' }, { field: KNOB.vision, value: 'off' }],
      lift: null,
    });
    expect(fields).toEqual({ profile: { reasoning: { mode: 'on', budget: 8192 }, vision: { projector: 'off' } } });
    const unlimited = fieldsFor({ row: rowOf, catalog, edits: [{ field: KNOB.reasoningBudget, value: 'unlimited' }], lift: null });
    expect(unlimited).toEqual({ profile: { reasoning: { budget: 'unlimited' } } });
  });

  it('takes the lifted arguments out of the row’s arguments, once each', () => {
    expect(argsAfterLift(['--jinja', '-ctk', 'q8_0', '-ctv', 'q8_0'], ['-ctk q8_0', '-ctv q8_0'])).toEqual(['--jinja']);
    expect(argsAfterLift(['-c', '1', '-c', '1'], ['-c 1'])).toEqual(['-c', '1']);
    const fields = fieldsFor({
      row: rowOf,
      catalog,
      edits: [{ field: KNOB.kvK, value: 'q8_0' }],
      lift: { from: ['--jinja', '-ctk', 'q8_0'], to: ['/home/user/machine/path'], lifted: ['-ctk q8_0'] },
    });
    // The arguments written back are the file's own, never the expanded `to` of the diff.
    expect(fields).toEqual({ profile: { kv: { k: 'q8_0' } }, args: ['--jinja'] });
  });

  it('the fixture merges what is written into the row, and refuses a model that is not there', () => {
    const edited = editModelEffect(ready.product, { action: 'edit_model', key: 'aster-35b-a3b', fields: { context: 65_536 } });
    expect(edited.error).toBeNull();
    expect(edited.product.catalog.models.find((entry) => entry.key === 'aster-35b-a3b')?.context).toBe(65_536);
    expect(editModelEffect(ready.product, { action: 'edit_model', key: 'nobody', fields: {} }).error).toContain('nobody');
  });

  it('a restart runs the memory the row has now', () => {
    const edited = editModelEffect(ready.product, { action: 'edit_model', key: 'strata-swift-1-5-iq3-s', fields: { context: 65_536 } });
    expect(runningContext(restartedDashboard(dashboard, edited.product), 'strata-swift-1-5-iq3-s')).toBe(65_536);
  });
});

describe('the argument diff', () => {
  it('strikes what the lift takes out, as one part per occurrence', () => {
    expect(argvParts(['--jinja', '-ctk', 'q8_0', '-ctv', 'q8_0'], ['-ctk q8_0', '-ctv q8_0'])).toEqual([
      { kind: 'plain', text: '--jinja' },
      { kind: 'replaced', text: '-ctk q8_0' },
      { kind: 'replaced', text: '-ctv q8_0' },
    ]);
    expect(argvParts(['a', 'b'], [])).toEqual([
      { kind: 'plain', text: 'a' },
      { kind: 'plain', text: 'b' },
    ]);
  });

  it('the fixture lifts the cache precision of a row that has it as raw arguments, and the preview carries the diff', () => {
    const lifted = preview('gale-code-24b', [{ field: KNOB.kvK, value: 'f16' }]);
    expect(lifted.lift_required?.lifted).toEqual(['-ctk q8_0', '-ctv q8_0']);
    expect(lifted.identity_change?.profile_id.changed).toBe(true);
    expect(preview('gale-code-24b').lift_required).toBeNull();
    expect(preview('aster-35b-a3b', [{ field: KNOB.kvK, value: 'f16' }]).lift_required).toBeNull();
  });
});

describe('expert_adds_below_and_never_moves_simple_controls', () => {
  it('the Simple controls are four, in the order of the page, with ids the Expert view keeps', () => {
    expect(SIMPLE_CONTROLS).toEqual(['context', 'preset', 'vision', 'thinking']);
    expect(SIMPLE_CONTROLS.map(controlId)).toEqual(['md-context', 'md-preset', 'md-vision', 'md-thinking']);
  });

  it('the values of a choice a person read back are the values of the preview', () => {
    expect(valueOf(preview('aster-35b-a3b'), KNOB.context)).toBe('262144');
  });
});

// Found natively (Swift 1.5 and an own Q2_0 file on Strata, 5090): every step of the memory slider but
// the saved one read "cannot say yet", because a staged launch of a row with its experts in system
// memory has no resident estimate. The preview now carries the daemon's fit of that launch.
describe('a staged memory of a Strata row is judged by the fit the preview carries', () => {
  it('draws the staged fit, says it fits, and stays unknown only where the preview carries none', async () => {
    const windows = await loadScenario('windows');
    if (windows.preview === null) throw new Error('the windows scenario has no preview');
    const row = { fit: { verdict: 'system_memory' as const, split: { weights_gpu_mib: 20_000, weights_ram_mib: 30_000, kv_mib: 500, projector_mib: 0, overhead_mib: 2_000 } } };
    const staged = { ...windows.preview, estimate: { ...windows.preview.estimate, total_mib: null }, verdict: { state: 'unknown' as const }, fit: { verdict: 'system_memory' as const, split: { weights_gpu_mib: 20_000, weights_ram_mib: 30_000, kv_mib: 3_300, projector_mib: 0, overhead_mib: 2_000 }, commit_tight: null, reserve_short: null } };
    const plan = needOf(true, staged, row);
    expect(plan).toEqual({ cardMib: 25_300, ramMib: 30_000, verdict: 'system' });
    const rail = railOf(staged, { plan, card: null, ramModelMib: 0, staging: true });
    expect(rail.modelMib).toBe(25_300);
    for (const language of ['de', 'en'] as const) {
      const words = verdictWords(rail, createI18n(language));
      expect(words.state).toBe('half');
      expect(words.reason).toBeNull();
    }
    expect(needOf(true, { ...staged, fit: null }, row as unknown as Pick<ModelRow, 'fit'>)).toBeNull();
    expect(needOf(false, staged, row as unknown as Pick<ModelRow, 'fit'>)).toEqual({ cardMib: 22_500, ramMib: 30_000, verdict: 'system' });
  });
});
