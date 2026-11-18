import { renderToStaticMarkup } from 'react-dom/server';
import { beforeAll, describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import type { ModelRow } from '../../../api';
import { ProfilePreviewSchema, type ProfilePreview } from '../../../api/preview';
import wire from '../../../api/wire/engine-previews.json';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { I18nProvider } from '../../../i18n/react';
import { ContextControl } from '../ContextControl';
import { ThinkingControl, VisionControl } from '../ChoiceControls';
import { thinkingIds, thinkingKindOf, thinkingOffer, thinkingReading } from '../choices';
import { KNOB, availability } from '../knobs';
import { NOTHING_STAGED } from '../staging';
import { shownOf } from '../shown';
import { visionOf } from '../vision';
import { editsOf } from '../staging';
import type { ModelDetail } from '../useModelDetail';

// The model page of one row of every engine, over what the library says of each
// (`wire/engine-previews.json`, written by `desktop::engine_previews_wire_tests` from real previews of
// synthetic rows): the memory of every engine is a slider that takes an edit, the thinking is a
// control where the engine has a start setting for it and says why where it has none, and no control
// of an engine that could work is greyed out. The wire is the library's, so a declaration that is added
// or taken away fails the library's test first and this one after it.

const KINDS = ['llama-cpp', 'vllm', 'ninfer', 'freetoken', 'strata', 'polystrata', 'edge0', 'basalt'] as const;
type Kind = (typeof KINDS)[number];

const NAMES: Readonly<Record<Kind, string>> = {
  'llama-cpp': 'llama.cpp',
  vllm: 'vLLM',
  ninfer: 'NInfer',
  freetoken: 'FreeToken',
  strata: 'Strata',
  polystrata: 'PolyStrata',
  edge0: 'Edge0',
  basalt: 'Basalt',
};

const noop = (): void => undefined;

let base: ModelRow;

beforeAll(async () => {
  const ready = await loadScenario('ready');
  const row = ready.dashboard?.models.models[0];
  if (row === undefined) throw new Error('the ready scenario has no row');
  base = row;
});

function previewOf(kind: Kind): ProfilePreview {
  return ProfilePreviewSchema.parse((wire.engines as Record<string, unknown>)[kind]);
}

function rowOf(kind: Kind, preview: ProfilePreview): ModelRow {
  const memory = preview.knobs.find((knob) => knob.name === KNOB.context)?.value;
  return {
    ...base,
    backend: NAMES[kind],
    backend_kind: kind,
    engine_family: kind,
    context: Number(memory ?? 8192),
    slot_context: null,
    capabilities: ['reasoning'],
  };
}

function detailOf(kind: Kind): ModelDetail {
  const preview = previewOf(kind);
  const row = rowOf(kind, preview);
  const shown = shownOf({ row, baseline: preview, gated: preview, reading: preview, staged: NOTHING_STAGED, launchMemory: null, mtpHead: null, ceiling: preview.max_context?.tokens ?? null });
  return {
    row,
    name: row.display_name,
    runningContext: null,
    ...shown,
    mtpHead: null,
    thinks: null,
    running: false,
    upgrade: null,
    costs: { prices: new Map(), pending: false, known: false },
    followers: [],
    memoryNote: null,
    baseline: preview,
    gated: preview,
    shown: preview,
    reach: null,
    extension: null,
    extended: false,
    edits: [],
    rail: null,
    apply: { busy: false },
    staged: NOTHING_STAGED,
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

/** The attributes of a control that is switched off (the class names hold `disabled:` for the look of one). */
const SWITCHED_OFF = /(^|\s)(disabled=""|data-disabled)/;

/** The radios of a drawn choice: every `<button role="radio">`, with whether it is switched off. */
function radios(html: string): readonly { readonly label: string; readonly disabled: boolean }[] {
  return [...html.matchAll(/<button([^>]*)role="radio"([^>]*)>([^<]*)<\/button>/g)].map((match) => ({
    label: match[3] ?? '',
    disabled: SWITCHED_OFF.test(`${match[1] ?? ''}${match[2] ?? ''}`),
  }));
}

describe('the memory of every engine is a slider that takes an edit', () => {
  for (const kind of KINDS) {
    it(`${kind}: editable, drawn in both languages, and no word of an engine without the setting`, () => {
      const preview = previewOf(kind);
      expect(availability(preview, KNOB.context), kind).toEqual({ kind: 'editable' });
      const detail = detailOf(kind);
      for (const language of ['en', 'de'] as const) {
        const html = draw(<ContextControl detail={detail} />, language);
        expect(html, `${kind} ${language}`).toContain('role="slider"');
        expect(html, `${kind} ${language}`).not.toMatch(SWITCHED_OFF);
        expect(html, `${kind} ${language}`).not.toContain('does not offer a memory setting');
        expect(html, `${kind} ${language}`).not.toContain('keine Gedächtnis-Einstellung');
      }
      // A move of the slider is an edit of the memory the row is saved with.
      const staged = editsOf({ ...NOTHING_STAGED, context: 65_536 }, preview, null);
      expect(staged, kind).toEqual([{ field: KNOB.context, value: '65536' }]);
    });
  }

  it('is told from a slider that is switched off by the same pattern: the setting an engine does not declare', () => {
    const detail = detailOf('edge0');
    const gone: ProfilePreview = { ...previewOf('edge0'), knobs: previewOf('edge0').knobs.filter((knob) => knob.name !== KNOB.context) };
    const absent = { ...detail, gated: gone, contextAvailability: availability(gone, KNOB.context) } as unknown as ModelDetail;
    const html = draw(<ContextControl detail={absent} />);
    expect(html).toMatch(SWITCHED_OFF);
    expect(html).toContain('does not offer a memory setting here');
  });

  it('stops at the length the model’s own header states, where the library read one', () => {
    for (const [kind, tokens] of [['llama-cpp', 32_768], ['vllm', 40_960], ['freetoken', 40_960], ['edge0', 262_144]] as const) {
      const preview = previewOf(kind);
      expect(preview.max_context?.tokens, kind).toBe(tokens);
      const stops = detailOf(kind).stops;
      expect(Math.max(...stops), kind).toBe(tokens);
    }
    // Edge0's model states 262,144 tokens in its skeleton; the page's top stop is 256K and no more.
    expect(draw(<ContextControl detail={detailOf('edge0')} />)).toContain('256K');
  });
});

describe('the thinking of every engine is a control where the engine has a start setting for it', () => {
  const WITH = ['llama-cpp', 'vllm', 'ninfer', 'strata', 'polystrata', 'edge0', 'basalt'] as const;

  for (const kind of WITH) {
    it(`${kind}: its choices are on, and its words are the engine’s own kind of setting`, () => {
      const preview = previewOf(kind);
      const detail = detailOf(kind);
      const html = draw(<ThinkingControl detail={detail} />);
      const found = radios(html);
      expect(found.length, kind).toBe(thinkingIds(preview).length);
      expect(found.every((radio) => !radio.disabled), `${kind}: ${html}`).toBe(true);
      for (const id of thinkingIds(preview)) expect(thinkingOffer(preview, id).ok, `${kind} ${id}`).toBe(true);
      const german = draw(<ThinkingControl detail={detail} />, 'de');
      expect(radios(german).length, kind).toBe(found.length);
      expect(radios(german).every((radio) => !radio.disabled), kind).toBe(true);
    });
  }

  it('Edge0 takes a level for the requests that name none, like Strata: three choices, the highest is the engine’s `high`', () => {
    const preview = previewOf('edge0');
    expect(thinkingKindOf(preview)).toBe('level');
    expect(radios(draw(<ThinkingControl detail={detailOf('edge0')} />)).map((radio) => radio.label)).toEqual(['Off', 'Short', 'Thorough']);
    expect(draw(<ThinkingControl detail={detailOf('edge0')} />)).toContain('The default for requests that name no level');
    expect(thinkingOffer(preview, 'thorough')).toEqual({ ok: true, edits: [{ field: KNOB.reasoningMode, value: 'xhigh' }] });
    expect(thinkingOffer(preview, 'short')).toEqual({ ok: true, edits: [{ field: KNOB.reasoningMode, value: 'low' }] });
    expect(thinkingOffer(preview, 'off')).toEqual({ ok: true, edits: [{ field: KNOB.reasoningMode, value: 'off' }] });
    // A row that states nothing leaves the level to the engine and the model.
    expect(thinkingReading(preview)).toEqual({ kind: 'known', value: null });
    expect(draw(<ThinkingControl detail={detailOf('edge0')} />, 'de')).toContain('Nicht festgelegt: es gilt der Standard der Engine');
  });

  it('vLLM has a switch and no more: Off and On, said so, and "Short" is not a choice of its page', () => {
    const preview = previewOf('vllm');
    expect(thinkingKindOf(preview)).toBe('switch');
    expect(thinkingIds(preview)).toEqual(['off', 'thorough']);
    const html = draw(<ThinkingControl detail={detailOf('vllm')} />);
    expect(radios(html).map((radio) => radio.label)).toEqual(['Off', 'On']);
    expect(html).toContain('knows thinking only as on or off');
    expect(html).not.toContain('Short');
    const german = draw(<ThinkingControl detail={detailOf('vllm')} />, 'de');
    expect(radios(german).map((radio) => radio.label)).toEqual(['Aus', 'An']);
    expect(german).toContain('nur als An oder Aus');
    expect(thinkingOffer(preview, 'off')).toEqual({ ok: true, edits: [{ field: KNOB.reasoningMode, value: 'off' }] });
    expect(thinkingOffer(preview, 'thorough')).toEqual({ ok: true, edits: [{ field: KNOB.reasoningMode, value: 'on' }] });
    expect(thinkingOffer(preview, 'short').ok).toBe(false);
    expect(editsOf({ ...NOTHING_STAGED, thinking: 'off' }, preview, null)).toEqual([{ field: KNOB.reasoningMode, value: 'off' }]);
  });

  it('reads the switch of a vLLM row from the keywords its command states', () => {
    const preview = previewOf('vllm');
    const stated = (value: string) => ({ ...preview, knobs: preview.knobs.map((knob) => (knob.name === KNOB.reasoningMode ? { ...knob, value, source: 'row' as const } : knob)) });
    expect(thinkingReading(preview)).toEqual({ kind: 'known', value: null });
    expect(thinkingReading(stated('{"enable_thinking": false}'))).toEqual({ kind: 'known', value: 'off' });
    expect(thinkingReading(stated('{"enable_thinking": true}'))).toEqual({ kind: 'known', value: 'thorough' });
    // Keywords of another shape are the engine's own and no choice of the page.
    expect(thinkingReading(stated('{"thinking": true}'))).toEqual({ kind: 'known', value: null });
    // Choosing Off again where the row already states it changes nothing.
    expect(editsOf({ ...NOTHING_STAGED, thinking: 'off' }, stated('{"enable_thinking": false}'), null)).toEqual([]);
  });

  it('FreeToken has no start setting for the thinking and says so, naming the engine, in both languages', () => {
    const preview = previewOf('freetoken');
    expect(thinkingReading(preview)).toEqual({ kind: 'unknown' });
    const html = draw(<ThinkingControl detail={detailOf('freetoken')} />);
    expect(html).not.toContain('role="radiogroup"');
    expect(html).toContain('FreeToken has no thinking setting at start. Apps can ask for thinking in each request, or the model decides.');
    const german = draw(<ThinkingControl detail={detailOf('freetoken')} />, 'de');
    expect(german).not.toContain('role="radiogroup"');
    expect(german).toContain('FreeToken hat beim Start keine Einstellung für das Nachdenken.');
  });
});

describe('Edge0 reads images with a reader on the processor, and PolyStrata reads none', () => {
  it('gives an Edge0 row a live switch whose line says where the reader runs, in both languages', () => {
    const row = rowOf('edge0', previewOf('edge0'));
    // The summary lists no offer for this row: the engine alone says the reader runs on the processor.
    const state = visionOf(false, null, null, row.backend_kind);
    expect(state.hasSwitch).toBe(true);
    expect(state.line).toBe('offProcessor');
    const detail = { ...detailOf('edge0'), vision: state } as unknown as ModelDetail;
    const html = draw(<VisionControl detail={detail} />);
    expect(html).toContain('role="switch"');
    expect(html).not.toMatch(SWITCHED_OFF);
    expect(html).toContain('Off. Switched on, the picture reader runs on the processor and takes no GPU memory.');
    expect(html).not.toContain('does not read images');
    const german = draw(<VisionControl detail={detail} />, 'de');
    expect(german).toContain('Aus. Eingeschaltet läuft der Bildleser auf dem Prozessor und braucht keinen GPU-Speicher.');
    expect(german).not.toContain('liest keine Bilder');
  });

  it('keeps the sentence of an engine that reads none for PolyStrata, and draws no switch', () => {
    const row = rowOf('polystrata', previewOf('polystrata'));
    const state = visionOf(false, null, null, row.backend_kind);
    expect(state.hasSwitch).toBe(false);
    expect(state.line).toBe('engineNone');
    const detail = { ...detailOf('polystrata'), vision: state } as unknown as ModelDetail;
    expect(draw(<VisionControl detail={detail} />)).toContain('This engine does not read images.');
    expect(draw(<VisionControl detail={detail} />)).not.toContain('role="switch"');
    expect(draw(<VisionControl detail={detail} />, 'de')).toContain('Diese Engine liest keine Bilder.');
  });
});
