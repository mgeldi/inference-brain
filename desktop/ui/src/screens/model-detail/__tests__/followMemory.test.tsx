import { renderToStaticMarkup } from 'react-dom/server';
import { beforeEach, describe, expect, it } from 'vitest';

import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { expertPreview, savedArgsOf } from '../../../api/fixtureExpert';
import { modelPreview } from '../../../api/fixtureModelDetail';
import { withStrataCatalog, withStrataRow } from '../../../api/fixtureStrata';
import type { Dashboard, ModelRow } from '../../../api';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { I18nProvider } from '../../../i18n/react';
import { ContextControl } from '../ContextControl';
import { configuredContext } from '../context';
import { KNOB } from '../knobs';
import { followersOf, memoryNoteOf, shownOf } from '../shown';
import { NOTHING_STAGED } from '../staging';
import type { ModelDetail } from '../useModelDetail';

// What the Memory control says under the slider (fix round): the figures the memory bounds,
// shown as following it when the row states them above the bound, and what the memory and a rope
// scaling of the row say of each other. And the memory of a slot that a row only states as a total.

const KEY = 'aster-35b-a3b';
const noop = (): void => undefined;

let ready: Scenario;
let dashboard: Dashboard;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  dashboard = ready.dashboard;
});

/** The Strata row of the fixture with its two figures typed (131072 and 32768), the memory staged at `tokens`. */
function strata(tokens: number | null): { readonly row: ModelRow; readonly preview: ProfilePreview } {
  const shown = withStrataRow(dashboard, KEY, 'set');
  const product = withStrataCatalog(ready.product, KEY, 'set');
  const row = shown.models.models.find((candidate) => candidate.key === KEY);
  if (row === undefined || ready.preview === null) throw new Error('no row');
  const edits: readonly KnobEdit[] = tokens === null ? [] : [{ field: KNOB.context, value: String(tokens) }];
  const base = modelPreview(ready.preview, { modelKey: KEY, edits, product, dashboard: shown, search: '' });
  return { row, preview: expertPreview(base, { modelKey: KEY, edits, args: savedArgsOf(product, KEY), product, dashboard: shown }) };
}

function detailOf(row: ModelRow, preview: ProfilePreview, memory: number | null): ModelDetail {
  const staged = memory === null ? NOTHING_STAGED : { ...NOTHING_STAGED, context: memory };
  const shown = shownOf({ row, baseline: preview, gated: preview, reading: preview, staged, launchMemory: null, mtpHead: null });
  return {
    row,
    runningContext: null,
    ...shown,
    followers: followersOf(preview),
    memoryNote: memoryNoteOf(preview, shown.shownContext),
    // Nothing is offered past the model's own length, and nothing is staged: the extension has its own tests.
    reach: null,
    extension: null,
    extended: false,
    edits: [],
    staged,
    apply: { busy: false },
    setContextIndex: noop,
    commitContext: noop,
  } as unknown as ModelDetail;
}

function draw(node: React.ReactNode, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <TooltipProvider>{node}</TooltipProvider>
    </I18nProvider>,
  );
}

describe('the figures that follow the memory', () => {
  it('a row whose figures fit the memory shows none of them', () => {
    const { preview } = strata(null);
    expect(followersOf(preview)).toEqual([]);
  });

  it('every stop below the figures lowers them to the bound the engine takes, and says so', () => {
    for (const [memory, answer, window] of [
      [131_072, 131_071, 32_768],
      [65_536, 65_535, 32_768],
      [32_768, 32_767, 32_768],
      [16_384, 16_383, 16_384],
      [4096, 4095, 4096],
    ] as const) {
      const { preview } = strata(memory);
      const lowered = followersOf(preview);
      const at = String(memory);
      expect(lowered.find((figure) => figure.name === 'answer')?.tokens, at).toBe(answer);
      // The window is within the memory: it follows only below 32768.
      expect(lowered.find((figure) => figure.name === 'window')?.tokens, at).toBe(memory < 32_768 ? window : undefined);
    }
  });

  it('is drawn under the slider in both languages, with the figure the launch carries', () => {
    const { row, preview } = strata(16_384);
    const english = draw(<ContextControl detail={detailOf(row, preview, 16_384)} />);
    expect(english).toContain('Answer limit 16K (follows the memory)');
    expect(english).toContain('Memory kept on the GPU 16K (follows the memory)');
    const german = draw(<ContextControl detail={detailOf(row, preview, 16_384)} />, 'de');
    expect(german).toContain('Antwortlimit 16K (folgt dem Gedächtnis)');
    expect(german).toContain('Auf der GPU gehaltenes Gedächtnis 16K (folgt dem Gedächtnis)');
    // At the row's own memory nothing follows and nothing is drawn.
    const own = strata(null);
    const quiet = draw(<ContextControl detail={detailOf(own.row, own.preview, null)} />);
    expect(quiet).not.toContain('follows the memory');
  });
});

describe('what the memory and the rope scaling of a row say of each other', () => {
  /** `preview` with a stretched row: yarn from 262144, and a model that reads 1M so stretched. */
  function stretched(preview: ProfilePreview, ceiling: number | null): ProfilePreview {
    const knobs = preview.knobs.map((knob) => {
      if (knob.name === KNOB.ropeScaling) return { ...knob, value: 'yarn' };
      if (knob.name === KNOB.ropeOriginal) return { ...knob, value: '262144' };
      return knob;
    });
    const withRope = knobs.some((knob) => knob.name === KNOB.ropeScaling)
      ? knobs
      : [
          ...knobs,
          { name: KNOB.ropeScaling, knob: 'rope', fields: ['scaling'], value: 'yarn', source: 'raw' as const, takes: '', gate: { state: 'editable' as const } },
          { name: KNOB.ropeOriginal, knob: 'rope', fields: ['original_context'], value: '262144', source: 'raw' as const, takes: '', gate: { state: 'editable' as const } },
        ];
    return { ...preview, knobs: withRope, max_context: ceiling === null ? null : { tokens: ceiling, widened_by_rope_scaling: true } };
  }

  it('a stretched row at a memory the model reads without the stretch is told it is not needed', () => {
    const { preview } = strata(null);
    const row = stretched(preview, 1_048_576);
    expect(memoryNoteOf(row, 262_144)).toEqual({ kind: 'unneeded', tokens: 262_144 });
    expect(memoryNoteOf(row, 4096)).toEqual({ kind: 'unneeded', tokens: 262_144 });
    // Past where it stretches from, the stretch is what the row needs.
    expect(memoryNoteOf(row, 524_288)).toBeNull();
    expect(memoryNoteOf(row, 1_048_576)).toBeNull();
  });

  it('a memory past what the model reads as the row is set up is told so, stretched or not', () => {
    const { preview } = strata(null);
    const plain: ProfilePreview = { ...preview, max_context: { tokens: 262_144, widened_by_rope_scaling: false } };
    expect(memoryNoteOf(plain, 262_144)).toBeNull();
    expect(memoryNoteOf(plain, 524_288)).toEqual({ kind: 'beyond', tokens: 262_144 });
    expect(memoryNoteOf(stretched(preview, 1_048_576), 2_097_152)).toEqual({ kind: 'beyond', tokens: 1_048_576 });
    // A model file that states no length is no ceiling.
    expect(memoryNoteOf({ ...preview, max_context: null }, 524_288)).toBeNull();
    expect(memoryNoteOf(null, 524_288)).toBeNull();
  });

  it('is drawn under the slider in both languages', () => {
    const { row, preview } = strata(null);
    const plain: ProfilePreview = { ...preview, max_context: { tokens: 262_144, widened_by_rope_scaling: false } };
    const english = draw(<ContextControl detail={detailOf({ ...row, context: 524_288 }, plain, 524_288)} />);
    expect(english).toContain('the model reads 256K at most');
    expect(english).toContain('rope scaling');
    const german = draw(<ContextControl detail={detailOf({ ...row, context: 524_288 }, plain, 524_288)} />, 'de');
    expect(german).toContain('liest das Modell höchstens 256K');
    const loose = stretched(preview, 1_048_576);
    expect(draw(<ContextControl detail={detailOf(row, loose, null)} />)).toContain('Up to 256K the model does not need it');
  });
});

describe('the memory of a slot a row only states as a total', () => {
  it('shares the total out among the slots of a row that divides it, and knows none when the slots are not known', () => {
    const { row } = strata(null);
    const llama: ModelRow = { ...row, slot_policy: 'split_evenly', slot_context: null, context: 262_144, effective_slots: 4 };
    expect(configuredContext(llama, null)).toBe(65_536);
    // A total is not the memory of a slot: with no slot count there is no figure to show.
    expect(configuredContext({ ...llama, effective_slots: null }, null)).toBeNull();
    // A row that gives every slot the whole memory shows the whole of it.
    expect(configuredContext({ ...llama, slot_policy: 'replicated' }, null)).toBe(262_144);
    expect(configuredContext({ ...llama, slot_policy: null, effective_slots: null }, null)).toBe(262_144);
  });
});
