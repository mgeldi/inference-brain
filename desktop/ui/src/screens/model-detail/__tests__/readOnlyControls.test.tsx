import { renderToStaticMarkup } from 'react-dom/server';
import { beforeEach, describe, expect, it } from 'vitest';

import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { expertPreview } from '../../../api/fixtureExpert';
import { modelPreview } from '../../../api/fixtureModelDetail';
import { asStrataRow, withStrataCatalog, withStrataRow, type StrataMode } from '../../../api/fixtureStrata';
import { savedArgsOf } from '../../../api/fixtureExpert';
import type { Dashboard, ModelRow } from '../../../api';
import type { KnobEdit, KnobState, ProfilePreview } from '../../../api/preview';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { ContextControl } from '../ContextControl';
import { PresetControl, ThinkingControl, VisionControl } from '../ChoiceControls';
import { editsOf, NOTHING_STAGED, type Staged } from '../staging';
import { thinkingOffer, thinkingReading, visionReading } from '../choices';
import { configuredContext, LADDER } from '../context';
import { availability, KNOB, type Availability } from '../knobs';
import { followersOf, memoryNoteOf, shownOf, type Shown } from '../shown';
import type { ModelDetail } from '../useModelDetail';
import { kText } from '../words';

// The controls of the Simple view that cannot be changed show what the row really has. The
// owner's Strata row showed "4K" on a disabled memory slider, a picture reader that was "on" and a
// thinking level that was "Thorough", none of which the row stated: the controls fell back to the
// first stop, to "on" and to the default of an editable control. These tests put every way a
// control can be unavailable (locked, held by a raw argument, absent, not read yet) through the
// code that decides what is shown, and then through the components that draw it.

const KEY = 'aster-35b-a3b';
const noop = (): void => undefined;

let ready: Scenario;
let document: ProfilePreview;
let dashboard: Dashboard;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  document = ready.preview;
  dashboard = ready.dashboard;
});

/** The row of the model page and its preview, for an engine the fixture describes. */
function pageOf(mode: StrataMode | null, edits: readonly KnobEdit[] = []): { readonly row: ModelRow; readonly preview: ProfilePreview } {
  const shown = withStrataRow(dashboard, KEY, mode);
  const product = withStrataCatalog(ready.product, KEY, mode);
  const row = shown.models.models.find((candidate) => candidate.key === KEY);
  if (row === undefined) throw new Error('no row');
  const base = modelPreview(document, { modelKey: KEY, edits, product, dashboard: shown, search: '' });
  const preview = expertPreview(base, { modelKey: KEY, edits, args: savedArgsOf(product, KEY), product, dashboard: shown });
  return { row, preview };
}

function otherEngine(key: string): { readonly row: ModelRow; readonly preview: ProfilePreview } {
  const row = dashboard.models.models.find((candidate) => candidate.key === key);
  if (row === undefined) throw new Error(`no row ${key}`);
  const base = modelPreview(document, { modelKey: key, edits: [], product: ready.product, dashboard, search: '' });
  return { row, preview: expertPreview(base, { modelKey: key, edits: [], args: savedArgsOf(ready.product, key), product: ready.product, dashboard }) };
}

/** `preview` without the knob `name`: an engine that declares no such setting. */
function without(preview: ProfilePreview, ...names: readonly string[]): ProfilePreview {
  return { ...preview, knobs: preview.knobs.filter((knob) => !names.includes(knob.name)) };
}

/** `preview` with the knob `name` changed. */
function changed(preview: ProfilePreview, name: string, change: Partial<KnobState>): ProfilePreview {
  return { ...preview, knobs: preview.knobs.map((knob) => (knob.name === name ? { ...knob, ...change } : knob)) };
}

const GATES = {
  editable: { state: 'editable' },
  locked: { state: 'locked', reason: 'the engine cannot take it', link: 'raw-args' },
  raw: { state: 'set_by_raw', arg: '--synthetic' },
} as const satisfies Record<string, KnobState['gate']>;

function shownFor(row: ModelRow, preview: ProfilePreview | null, staged: Staged = NOTHING_STAGED, mtpHead: boolean | null = null): Shown {
  return shownOf({ row, baseline: preview, gated: preview, reading: preview, staged, launchMemory: null, mtpHead });
}

/** The page's model, with what the controls read and nothing that moves: the controls draw from this. */
function detailOf(row: ModelRow, preview: ProfilePreview | null, staged: Staged = NOTHING_STAGED, mtpHead: boolean | null = null, thinks: boolean | null = null): ModelDetail {
  const shown = shownFor(row, preview, staged, mtpHead);
  // Only what the four controls read is real; the rest of the hook's result is not drawn by them.
  return {
    row,
    name: row.display_name,
    runningContext: null,
    ...shown,
    mtpHead,
    thinks,
    running: false,
    upgrade: null,
    // The cards price their options from the shell's answer; this stub asks for nothing.
    costs: { prices: new Map(), pending: false, known: false },
    followers: followersOf(preview),
    memoryNote: memoryNoteOf(preview, shown.shownContext),
    baseline: preview,
    gated: preview,
    shown: preview,
    apply: { busy: false },
    staged,
    setContextIndex: noop,
    commitContext: noop,
    setPreset: noop,
    clearPreset: noop,
    setVision: noop,
    setThinking: noop,
  } as unknown as ModelDetail;
}

function draw(node: React.ReactNode, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <TooltipProvider>{node}</TooltipProvider>
    </I18nProvider>,
  );
}

const en = createI18n('en');

// --- the memory -----------------------------------------------------------------------------------

describe('the memory of a control that cannot be changed is the memory of the row', () => {
  const CONTEXTS = [8192, 65_536, 200 * 1024, 262_144, 524_288, 1_048_576, 3000];

  it('is never the smallest stop: every way the control can be unavailable, for every memory a row can have', () => {
    const { row, preview } = pageOf('set');
    const ways: Readonly<Record<string, (preview: ProfilePreview) => ProfilePreview | null>> = {
      editable: (one) => one,
      locked: (one) => changed(one, KNOB.context, { gate: GATES.locked }),
      raw: (one) => changed(one, KNOB.context, { gate: GATES.raw }),
      absent: (one) => without(one, KNOB.context),
      'not read yet': () => null,
    };
    for (const context of CONTEXTS) {
      const mine: ModelRow = { ...row, context };
      for (const [way, make] of Object.entries(ways)) {
        const at = `${way} ${String(context)}`;
        const held = make(preview);
        const state = shownFor(mine, held);
        // What the launch reads for the memory when there is a knob that does, else the row's own.
        const stated = held?.knobs.find((knob) => knob.name === KNOB.context)?.value ?? null;
        expect(state.shownContext, at).toBe(stated === null ? context : Number(stated));
        // The slider stands at the stop of that memory, which the ladder gains when it is not on it.
        expect(state.contextIndex, at).not.toBeNull();
        expect(state.stops[state.contextIndex ?? -1], at).toBe(state.shownContext);
        if ((state.shownContext ?? 0) > (LADDER[0] ?? 0)) expect(state.contextIndex, at).not.toBe(0);
      }
    }
  });

  it('draws the memory of the row on a disabled slider, in both languages', () => {
    const { row, preview } = pageOf('set');
    for (const language of ['en', 'de'] as const) {
      const text = createI18n(language);
      for (const gone of [without(preview, KNOB.context), null]) {
        const html = draw(<ContextControl detail={detailOf(row, gone)} />, language);
        expect(html, language).toContain(`<b>${kText(text, 262_144)}</b>`);
        expect(html, language).toContain('256K');
        expect(html, language).not.toContain('<b>4K</b>');
        expect(html, language).toContain('disabled');
      }
    }
  });

  it('says the engine offers no setting beside the real memory, and draws no stop for a row with none', () => {
    const { row, preview } = pageOf('set');
    const html = draw(<ContextControl detail={detailOf(row, without(preview, KNOB.context))} />);
    expect(html).toContain('does not offer a memory setting here');
    expect(html).toContain('<b>256K</b>');
    const none = draw(<ContextControl detail={detailOf({ ...row, context: 0, slot_context: null }, without(preview, KNOB.context))} />);
    expect(none).not.toContain('role="slider"');
    expect(none).toContain('No memory is set for this model');
    expect(configuredContext({ ...row, context: 0, slot_context: null }, null)).toBeNull();
  });

  it('prefers what the launch reads, then the memory per slot, then the memory of the row', () => {
    const { row, preview } = pageOf('set');
    expect(configuredContext(row, preview)).toBe(262_144);
    expect(configuredContext({ ...row, slot_context: 65_536 }, null)).toBe(65_536);
    expect(configuredContext({ ...row, slot_context: null, context: 131_072 }, null)).toBe(131_072);
    expect(configuredContext({ ...row, slot_context: 0, context: 131_072 }, without(preview, KNOB.context))).toBe(131_072);
  });

  it('a Strata row has the memory as a knob that takes an edit', () => {
    const { preview } = pageOf('set');
    expect(availability(preview, KNOB.context)).toEqual<Availability>({ kind: 'editable' });
    const staged = editsOf({ ...NOTHING_STAGED, context: 131_072 }, preview, null);
    expect(staged).toEqual([{ field: KNOB.context, value: '131072' }]);
  });
});

// --- the picture reader ---------------------------------------------------------------------------

describe('the picture reader shows the state the row has, or says it cannot tell', () => {
  it('an engine whose reader is a flag of the row reads on where the flag is and off where it is not', () => {
    const set = pageOf('set').preview;
    const bare = pageOf('bare').preview;
    expect(visionReading(set)).toEqual({ kind: 'known', value: true });
    expect(visionReading(bare)).toEqual({ kind: 'known', value: false });
    // The typed projector is not there to be read: the reading comes from the flag.
    expect(availability(set, KNOB.vision).kind).toBe('absent');
  });

  it('draws the flag as a switch that cannot be changed, and says where it is changed', () => {
    for (const [mode, checked] of [['set', 'true'], ['bare', 'false']] as const) {
      const { row, preview } = pageOf(mode);
      const html = draw(<VisionControl detail={detailOf(row, preview)} />);
      expect(html, mode).toContain('role="switch"');
      expect(html, mode).toContain(`aria-checked="${checked}"`);
      expect(html, mode).toContain('disabled');
      expect(html, mode).toContain('with an option in the model’s arguments');
    }
  });

  it('an engine that says nothing of the reader has no switch at all', () => {
    const { row, preview } = otherEngine('cinder-27b-awq');
    expect(visionReading(preview)).toEqual({ kind: 'unknown' });
    const html = draw(<VisionControl detail={detailOf({ ...row, capabilities: ['vision'] }, preview)} />);
    expect(html).not.toContain('role="switch"');
    expect(html).toContain('does not say whether the picture reader is on');
    const german = draw(<VisionControl detail={detailOf({ ...row, capabilities: ['vision'] }, preview)} />, 'de');
    expect(german).not.toContain('role="switch"');
    expect(german).toContain('sagt nicht, ob der Bildleser an ist');
  });

  it('a preview that is not here yet shows no state either', () => {
    expect(visionReading(null)).toEqual({ kind: 'unknown' });
    const { row } = pageOf('set');
    const html = draw(<VisionControl detail={detailOf(row, null)} />);
    expect(html).not.toContain('role="switch"');
  });

  it('a model that cannot read images shows the switch off, whatever the engine says', () => {
    const { row, preview } = pageOf('set');
    const html = draw(<VisionControl detail={detailOf({ ...row, capabilities: ['coding'] }, preview)} />);
    expect(html).toContain('aria-checked="false"');
    expect(html).toContain('This model does not read images');
  });

  it('an editable reader (llama.cpp) is unchanged: on unless the profile says off, and it can be switched', () => {
    const { row, preview } = otherEngine(KEY);
    expect(visionReading(preview)).toEqual({ kind: 'known', value: true });
    const html = draw(<VisionControl detail={detailOf(row, preview)} />);
    expect(html).toContain('aria-checked="true"');
    expect(html).not.toMatch(/<button[^>]*role="switch"[^>]*disabled=""/);
  });
});

// --- the thinking ---------------------------------------------------------------------------------

describe('the thinking shows the level the row has, or says nobody sets it here', () => {
  it('reads the effort a row states, and none for a row that states none', () => {
    expect(thinkingReading(pageOf('set').preview)).toEqual({ kind: 'known', value: 'thorough' });
    expect(thinkingReading(pageOf('bare').preview)).toEqual({ kind: 'known', value: null });
    for (const [word, level] of [['none', 'off'], ['low', 'short'], ['medium', null], ['high', 'thorough'], ['xhigh', 'thorough']] as const) {
      const { preview } = pageOf('bare');
      expect(thinkingReading(changed(preview, KNOB.reasoningMode, { value: word, source: 'raw' })), word).toEqual({ kind: 'known', value: level });
    }
  });

  it('a level held by the row’s argument is shown, with its choices off and the argument named', () => {
    const { row, preview } = pageOf('set');
    const html = draw(<ThinkingControl detail={detailOf(row, preview)} />);
    expect(html).toMatch(/<button[^>]*aria-checked="true"[^>]*>Thorough<\/button>/);
    expect(html.match(/aria-checked="true"/g)).toHaveLength(1);
    expect(html.match(/<button[^>]*role="radio"[^>]*>/g)?.filter((tag) => tag.includes('disabled=""'))).toHaveLength(3);
    expect(html).toContain('The raw argument --reasoning-effort sets thinking');
    expect(html).toContain('The default for requests that name no level');
  });

  it('a row that states no level shows none chosen, and says the model decides', () => {
    const { row, preview } = pageOf('bare');
    const html = draw(<ThinkingControl detail={detailOf(row, preview)} />);
    expect(html).not.toContain('aria-checked="true"');
    expect(html).toContain('Not set: the engine’s default');
    expect(html.match(/role="radio"/g)).toHaveLength(3);
    const german = draw(<ThinkingControl detail={detailOf(row, preview)} />, 'de');
    expect(german).toContain('Nicht festgelegt: es gilt der Standard der Engine');
  });

  it('an engine with no thinking setting shows no level and says how thinking is asked for', () => {
    const { row, preview } = otherEngine('cinder-27b-awq');
    expect(thinkingReading(preview)).toEqual({ kind: 'unknown' });
    const reasoning: ModelRow = { ...row, capabilities: ['reasoning'] };
    const html = draw(<ThinkingControl detail={detailOf(reasoning, preview)} />);
    expect(html).not.toContain('role="radiogroup"');
    expect(html).not.toContain('Thorough');
    expect(html).toContain('Apps can ask for thinking in each request, or the model decides');
    const german = draw(<ThinkingControl detail={detailOf(reasoning, preview)} />, 'de');
    expect(german).not.toContain('role="radiogroup"');
    expect(german).toContain('oder das Modell entscheidet selbst');
  });

  it('a knob that cannot be changed and states nothing is not "Thorough" either', () => {
    const { preview } = otherEngine(KEY);
    // Editable, nothing stated: the engine's default is what an editable control starts at.
    expect(thinkingReading(preview)).toEqual({ kind: 'known', value: 'thorough' });
    for (const gate of ['locked', 'raw'] as const) {
      const held = changed(changed(preview, KNOB.reasoningMode, { gate: GATES[gate] }), KNOB.reasoningBudget, { gate: GATES[gate] });
      expect(thinkingReading(held), gate).toEqual({ kind: 'known', value: null });
    }
    expect(thinkingReading(null)).toEqual({ kind: 'unknown' });
  });

  it('a level is previewed as an edit of reasoning.mode, and a no-op is not an edit', () => {
    const { preview } = pageOf('bare');
    expect(thinkingOffer(preview, 'thorough')).toEqual({ ok: true, edits: [{ field: KNOB.reasoningMode, value: 'xhigh' }] });
    expect(editsOf({ ...NOTHING_STAGED, thinking: 'short' }, preview, null)).toEqual([{ field: KNOB.reasoningMode, value: 'low' }]);
    expect(editsOf({ ...NOTHING_STAGED, thinking: 'off' }, preview, null)).toEqual([{ field: KNOB.reasoningMode, value: 'off' }]);
    // The row already runs `none`: choosing Off again changes nothing.
    const off = changed(preview, KNOB.reasoningMode, { value: 'none', source: 'row' });
    expect(editsOf({ ...NOTHING_STAGED, thinking: 'off' }, off, null)).toEqual([]);
  });
});

// --- the presets ----------------------------------------------------------------------------------

describe('the presets of an engine that does not bundle those settings', () => {
  it('say so without naming a setting the engine has, and choose nothing', () => {
    const { row, preview } = pageOf('set');
    expect(preview.knobs.some((knob) => knob.name === 'kv')).toBe(true);
    const html = draw(<PresetControl detail={detailOf(row, preview)} />);
    expect(html).not.toContain('aria-checked="true"');
    expect(html).toContain('does not offer them in that form');
    expect(html).not.toContain('has no memory-cache precision setting');
    const german = draw(<PresetControl detail={detailOf(row, preview)} />, 'de');
    expect(german).toContain('bietet sie nicht in dieser Form an');
  });
});

// --- what the model file says of the choices ---------------------------------------------------------

describe('the file of the model is what the presets are built for, and what the thinking follows', () => {
  it('says under the presets that the file has no head, and words the preset without the look-ahead, in both languages', () => {
    const { row, preview } = otherEngine(KEY);
    const chosen = detailOf(row, preview, { ...NOTHING_STAGED, preset: 'quality' }, false);
    const html = draw(<PresetControl detail={chosen} />);
    expect(html).toContain('This model file has no look-ahead head (MTP).');
    expect(html).toContain('A full-precision memory cache. The most exact answers.');
    expect(html).not.toContain('The most exact answers, fast.');
    const german = draw(<PresetControl detail={chosen} />, 'de');
    expect(german).toContain('Diese Modelldatei hat keinen Vorausschau-Kopf (MTP).');
    expect(german).toContain('Ein Gedächtnis-Cache in voller Genauigkeit. Die genauesten Antworten.');
  });

  it('does not blame the file for a missing head when the row\'s setup would add draft layers', () => {
    const { row, preview } = otherEngine(KEY);
    const chosen = detailOf(row, preview, { ...NOTHING_STAGED, preset: 'quality' }, false);
    const upgraded = { ...chosen, upgrade: { pairId: 'swift', bytes: 4.9 * 1024 ** 3, draftLayers: true } };
    expect(draw(<PresetControl detail={upgraded} />)).not.toContain('look-ahead head');
    expect(draw(<PresetControl detail={upgraded} />, 'de')).not.toContain('Vorausschau-Kopf');
    // An offer of another switch (no draft layers in the candidate) leaves the file's sentence as it is.
    const other = { ...chosen, running: true, upgrade: { pairId: 'swift-xxs', bytes: 0, draftLayers: false } };
    expect(draw(<PresetControl detail={other} />)).toContain('This model file has no look-ahead head (MTP).');
  });

  it('names the look-ahead for a file that has the head, and says nothing of a missing head', () => {
    const { row, preview } = otherEngine(KEY);
    const html = draw(<PresetControl detail={detailOf(row, preview, { ...NOTHING_STAGED, preset: 'speed' }, true)} />);
    expect(html).toContain('Like Balanced, but it looks further ahead. The fastest.');
    expect(html).not.toContain('no look-ahead head');
  });

  it('offers the thinking of a row that names no capability, when its file thinks, in both languages', () => {
    const { row, preview } = pageOf('bare');
    const noWords: ModelRow = { ...row, capabilities: [] };
    expect(noWords.capabilities.includes('reasoning')).toBe(false);
    const html = draw(<ThinkingControl detail={detailOf(noWords, preview, NOTHING_STAGED, null, true)} />);
    expect(html).toContain('role="radiogroup"');
    expect(html).not.toContain('This model does not think before answering.');
    const german = draw(<ThinkingControl detail={detailOf(noWords, preview, NOTHING_STAGED, null, true)} />, 'de');
    expect(german).toContain('role="radiogroup"');
    expect(german).not.toContain('denkt vor der Antwort nicht nach');
  });

  it('does not say a model does not think when neither its row nor its file says so (WIN-248)', () => {
    // NInfer's Qwen3: a .ninfer file has no chat template to read, the row names no capability, and
    // every answer was thinking while the page said "Dieses Modell denkt vor der Antwort nicht nach".
    const { row, preview } = pageOf('bare');
    const html = draw(<ThinkingControl detail={detailOf({ ...row, capabilities: [] }, preview, NOTHING_STAGED, null, null)} />);
    expect(html).not.toContain('This model does not think before answering.');
    const named = draw(<ThinkingControl detail={detailOf({ ...row, capabilities: ['vision'] }, preview, NOTHING_STAGED, null, null)} />);
    expect(named).toContain('This model does not think before answering.');
  });

  it('keeps the words of a model that does not think when its file says so', () => {
    const { row, preview } = pageOf('bare');
    const html = draw(<ThinkingControl detail={detailOf({ ...row, capabilities: [] }, preview, NOTHING_STAGED, null, false)} />);
    expect(html).toContain('This model does not think before answering.');
  });
});

// --- the rule, over everything ---------------------------------------------------------------------

describe('no control that cannot be changed falls back to a default', () => {
  const ENGINES = [
    ['llama.cpp', () => otherEngine(KEY)],
    ['a Strata row with its arguments set', () => pageOf('set')],
    ['a bare Strata row', () => pageOf('bare')],
    ['another engine', () => otherEngine('cinder-27b-awq')],
  ] as const;

  it('whatever the engine and whatever the gate of its knobs, a control shows a state the row has or none', () => {
    for (const [name, make] of ENGINES) {
      const { row: base, preview } = make();
      const row = { ...base, capabilities: ['coding', 'reasoning', 'vision'] };
      const gates: Record<string, (one: ProfilePreview) => ProfilePreview | null> = {
        none: (one) => one,
        locked: (one) => ({ ...one, knobs: one.knobs.map((knob) => ({ ...knob, gate: GATES.locked })) }),
        raw: (one) => ({ ...one, knobs: one.knobs.map((knob) => ({ ...knob, gate: GATES.raw })) }),
        absent: (one) => ({ ...one, knobs: [] }),
        unread: () => null,
      };
      for (const [way, apply] of Object.entries(gates)) {
        const at = `${name}, ${way}`;
        const held = apply(preview);
        const state = shownFor(row, held);
        // The memory is the row's, wherever it is read from.
        const statedMemory = held?.knobs.find((knob) => knob.name === KNOB.context)?.value;
        expect(state.shownContext, at).toBe(statedMemory === undefined || statedMemory === null ? row.context : Number(statedMemory));
        // The picture reader is a fact of a knob or it is unknown.
        const projector = held?.knobs.find((knob) => knob.name === KNOB.vision);
        const flag = held?.knobs.find((knob) => knob.name === KNOB.visionFlag && knob.knob === 'vision');
        if (projector === undefined && flag === undefined) expect(state.vision, at).toEqual({ kind: 'unknown' });
        if (projector === undefined && flag !== undefined) expect(state.vision, at).toEqual({ kind: 'known', value: flag.value === 'on' });
        // The thinking is a fact of a knob or it is unknown.
        const thinks = held?.knobs.some((knob) => knob.name === KNOB.reasoningMode || knob.name === KNOB.reasoningBudget) ?? false;
        if (!thinks) expect(state.thinking, at).toEqual({ kind: 'unknown' });
        // And the controls draw exactly that: no switch and no level where there is nothing to tell.
        const detail = detailOf(row, held);
        const vision = draw(<VisionControl detail={detail} />);
        const thinking = draw(<ThinkingControl detail={detail} />);
        expect(vision.includes('role="switch"'), at).toBe(state.vision.kind === 'known');
        expect(thinking.includes('role="radiogroup"'), at).toBe(state.thinking.kind === 'known');
        if (state.thinking.kind === 'known' && state.thinking.value === null) expect(thinking.includes('aria-checked="true"'), at).toBe(false);
      }
    }
  });

  it('a staged choice is a state the person chose, and a disabled control does not take one', () => {
    const { preview } = pageOf('bare');
    const state = shownFor(pageOf('bare').row, preview, { ...NOTHING_STAGED, thinking: 'short', vision: true });
    expect(state.thinking).toEqual({ kind: 'known', value: 'short' });
    expect(state.vision).toEqual({ kind: 'known', value: true });
    expect(en.t('modelDetail.vision.unknown')).not.toBe('');
  });

  it('the Strata fixture row is the shape of the reported one: 256K, images, thinking', () => {
    const row = asStrataRow(pageOf(null).row);
    expect(row.context).toBe(262_144);
    expect(row.capabilities).toEqual(['coding', 'reasoning', 'vision']);
    expect(row.engine_family).toBe('strata');
  });
});
