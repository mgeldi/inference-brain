// The previews the long-context tests start from: what the library says of a Strata row and of a
// llama.cpp row (`wire/engine-previews.json`: the knobs are the engine's own), with the
// `context_reach` the library's offer takes (`pairs/context.toml`, the document of the design's
// section 9.1). One place, so that every test of the extension reads the same shapes.
import wire from '../../../api/wire/engine-previews.json';
import { ProfilePreviewSchema, type ContextReach, type KnobEdit, type ProfilePreview } from '../../../api/preview';
import { KNOB } from '../knobs';

export type Kind = 'strata' | 'llama-cpp';

/** The library's preview of one row of `kind`, without any context_reach the wire may already carry. */
export function previewOf(kind: Kind): ProfilePreview {
  const document = ProfilePreviewSchema.parse((wire.engines as Record<string, unknown>)[kind]);
  return { ...document, context_reach: null };
}

/** The extension the table lists for a model trained for 256K on `kind`: YaRN x2 and x4, who vouches for it. */
export function offered(basis: 'maker' | 'engine' | 'measured', companions: readonly KnobEdit[] = [], scaleStated = true): NonNullable<ContextReach['extension']> {
  return {
    method: 'yarn',
    original_context: 262_144,
    max_tokens: 1_048_576,
    stops: [
      { tokens: 524_288, scale: '2' },
      { tokens: 1_048_576, scale: '4' },
    ],
    basis,
    scale_stated: scaleStated,
    source: 'https://example.org/docs/long-context',
    companions: [...companions],
  };
}

/** `preview` with the memory it states and the reach the library answers for it. */
export function withReach(preview: ProfilePreview, reach: ContextReach | null, memory = 262_144, ceiling = memory): ProfilePreview {
  const knobs = preview.knobs.map((knob) => (knob.name === KNOB.context ? { ...knob, value: String(memory), source: 'row' as const } : knob));
  return { ...preview, knobs, context_reach: reach, max_context: { tokens: ceiling, widened_by_rope_scaling: ceiling > 262_144 } };
}

/** The reach of a 256K model with an extension offered, the row's own rope words standing as `row` says. */
export function reachOffered(basis: 'maker' | 'engine' | 'measured' = 'engine', row: ContextReach['row'] = 'none', companions: readonly KnobEdit[] = [], scaleStated = true): ContextReach {
  return { trained_tokens: 262_144, row, family: { id: 'qwen3.8-flash-next', label: 'Qwen3.8 Flash Next', extends: true }, extension: offered(basis, companions, scaleStated) };
}

/** `preview` with a knob stating `value`, as a row that carries the rope words of an extension states them. */
export function stating(preview: ProfilePreview, values: Readonly<Record<string, string>>): ProfilePreview {
  return {
    ...preview,
    knobs: preview.knobs.map((knob) => (knob.name in values ? { ...knob, value: values[knob.name] ?? null, source: 'row' as const } : knob)),
  };
}

/** The three rope fields of the extension at a factor of 2 or 4. */
export function ropeOf(scale: '2' | '4', original = '262144'): Readonly<Record<string, string>> {
  return { 'rope.scaling': 'yarn', 'rope.scale': scale, 'rope.original_context': original };
}
