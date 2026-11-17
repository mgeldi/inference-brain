// A model whose memory reaches further than 256K, or says it does not, for the fixture build
// (`?reach=offered|native|unlisted|hand`). FIXTURE-ONLY: nothing here is in the production bundle
// (the dist audit finds no trace of it), and every row it describes is synthetic. The truth of a real
// row is the shell's `context_reach`, which the library works out of `pairs/context.toml`, the model
// file and the engine's knobs (`inference_brain::launch::context_reach`); this answers the same
// document, in the same shape (`ContextReachSchema` of `preview.ts`), for four kinds of model:
//
//   offered   trained for 256K, with an extension for it (YaRN x2 and x4: 512K and 1M)
//   native    trained for 1M itself: the slider is longer and nothing is marked
//   unlisted  trained for 256K, nothing known beyond it (an Edge0 row, say): the slider ends there
//   hand      an `offered` model whose catalog row is written by hand at 1M with the rope words of
//             an extension in its raw arguments, as the owner's rows are
//
// `?basis=maker|engine|measured` says who vouches for the extension of an `offered` model, and
// `?basis=derived` is the makers with no factor stated (the Qwen3 Coder's card): the page then says
// the factor is worked out, not the makers'.
//
// What the rope fields of the launch say moves with the edits the page stages and the fields it
// takes out (`unset`): the ceiling is the length the rope words stretch the model to, and the row
// is `managed` where the words are exactly what the slider writes, `custom` where they are anything else.
import type { ContextReach, ProfilePreview, ReachBasis } from './preview';
import { REACH_BASES } from './preview';
import type { Dashboard, ProductSnapshot } from './types';

export const REACH_KINDS = ['offered', 'native', 'unlisted', 'hand'] as const;
export type ReachKind = (typeof REACH_KINDS)[number];

/** The kind the page asked for, if it asked for one. */
export function reachModeOf(search: string): ReachKind | null {
  const asked = new URLSearchParams(search).get('reach');
  return REACH_KINDS.find((kind) => kind === asked) ?? null;
}

/** What the model files of the `offered`, `unlisted` and `hand` kinds state: 256K. */
const TRAINED = 262_144;
/** What a model that is itself trained for a million states. */
const NATIVE = 1_048_576;
const HAND_MEMORY = 1_048_576;

/** The stops an extension of a 256K model has: twice and four times the length. */
const STOPS = [
  { tokens: 524_288, scale: '2' },
  { tokens: 1_048_576, scale: '4' },
] as const;

/** The rope words of a row written by hand for 1M, as the owner's rows have them. */
const HAND_ARGS: readonly string[] = ['--rope-scaling', 'yarn', '--rope-scale', '4', '--yarn-orig-ctx', String(TRAINED)];

const FIELDS = ['rope.scaling', 'rope.scale', 'rope.original_context'] as const;

const SOURCE = 'https://example.org/docs/long-context';

function trainedOf(kind: ReachKind): number {
  return kind === 'native' ? NATIVE : TRAINED;
}

/** The dashboard whose row `key` has the memory the kind says (a row written by hand at 1M). */
export function withReachRow(dashboard: Dashboard, key: string | null, kind: ReachKind | null): Dashboard {
  if (kind !== 'hand' || key === null) return dashboard;
  const models = dashboard.models.models.map((row) => (row.key === key ? { ...row, context: HAND_MEMORY } : row));
  return { ...dashboard, models: { ...dashboard.models, models } };
}

function stringsOf(value: unknown): readonly string[] {
  return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === 'string') : [];
}

/**
 * The catalog whose row `key` is the kind of model the page asked for: a row of the `hand` kind is
 * written at 1M with its rope words in the raw arguments; a Strata row of the `offered` kind states
 * no cache window, so the extension offers one beside an extended size.
 */
export function withReachCatalog(product: ProductSnapshot, key: string | null, kind: ReachKind | null): ProductSnapshot {
  if (kind === null || key === null) return product;
  const models = product.catalog.models.map((row) => {
    if (row.key !== key) return row;
    if (kind === 'hand') {
      return { ...row, context: HAND_MEMORY, fields: { ...row.fields, args: [...stringsOf(row.fields.args), ...HAND_ARGS] } };
    }
    const profile = row.fields.profile;
    if (kind === 'offered' && typeof profile === 'object' && profile !== null && !Array.isArray(profile)) {
      const rest: Record<string, unknown> = { ...(profile as Record<string, unknown>) };
      Reflect.deleteProperty(rest, 'kv_resident');
      return { ...row, fields: { ...row.fields, profile: rest } };
    }
    return row;
  });
  return { ...product, catalog: { ...product.catalog, models } };
}

/** What a preview needs of the page's switches. */
export interface ReachSwitch {
  readonly kind: ReachKind | null;
  /** Who the page asks the extension to be vouched for by (`?basis=`, or `derived`), when it asks. */
  readonly basis: string | null;
}

function basisOf(asked: string | null): ReachBasis {
  const known = REACH_BASES.find((basis) => basis === asked);
  return known ?? 'maker';
}

/** How the launch's rope words stand to the product: none, exactly an offered stop (managed), or anything else. */
function rowOf(scaling: string | null, scale: string | null, original: string | null, trained: number): 'none' | 'managed' | 'custom' {
  if (scaling === null && scale === null && original === null) return 'none';
  const stop = STOPS.find((candidate) => candidate.scale === scale);
  return scaling === 'yarn' && stop !== undefined && (original === null || Number(original) === trained) ? 'managed' : 'custom';
}

/** The longest memory the launch's rope words stretch the model to: its own length, or the length times the factor of a YaRN. */
function ceilingOf(scaling: string | null, scale: string | null, original: string | null, trained: number): number {
  const factor = Number(scale);
  if (scaling !== 'yarn' || !Number.isFinite(factor) || factor <= 1) return trained;
  const from = Number(original);
  return Math.max(trained, Math.round((Number.isFinite(from) && from > 0 ? from : trained) * factor));
}

/** `preview` as the kind of model the page asked for: its `context_reach`, and the ceiling the launch's rope words give. */
export function reachPreview(preview: ProfilePreview, { kind, basis }: ReachSwitch): ProfilePreview {
  if (kind === null) return preview;
  const value = (name: string): string | null => preview.knobs.find((knob) => knob.name === name)?.value ?? null;
  const trained = trainedOf(kind);
  const [scaling, scale, original] = FIELDS.map(value);
  const row = rowOf(scaling ?? null, scale ?? null, original ?? null, trained);
  // An engine that declares no rope fields has no way to write an extension, whatever its model is.
  const writable = FIELDS.every((field) => preview.knobs.some((knob) => knob.name === field));
  const offers = (kind === 'offered' || kind === 'hand') && writable && row !== 'custom';
  const window = preview.knobs.some((knob) => knob.name === 'kv_resident') && value('kv_resident') === null;
  const reach: ContextReach = {
    trained_tokens: trained,
    row,
    family:
      kind === 'unlisted'
        ? null
        : kind === 'native'
          ? { id: 'glm-5.3-flash', label: 'GLM 5.3 Flash', extends: false }
          : { id: 'qwen3.8-flash-next', label: 'Qwen3.8 Flash Next', extends: true },
    extension: offers
      ? {
          method: 'yarn',
          original_context: trained,
          max_tokens: STOPS[STOPS.length - 1]?.tokens ?? trained,
          stops: STOPS.map((stop) => ({ ...stop })),
          basis: basisOf(basis),
          scale_stated: basis !== 'derived',
          source: SOURCE,
          companions: window ? [{ field: 'kv_resident', value: '32768' }] : [],
        }
      : null,
  };
  const tokens = ceilingOf(scaling ?? null, scale ?? null, original ?? null, trained);
  return { ...preview, context_reach: reach, max_context: { tokens, widened_by_rope_scaling: tokens > trained } };
}
