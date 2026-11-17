// What the Memory slider writes past the length a model was trained for. The library says what may
// be offered (`context_reach` of the preview, from `pairs/context.toml`): the stops, the factor of
// each, the way the extension is vouched for, the settings that go with it. This file turns that
// offer and a memory the person chose into the typed edits of the row, and nothing else: the window
// does no arithmetic of its own about which model may be stretched or by how much.
//
// The edits for a memory of `T` tokens per slot (design table 4.2):
//   - at most the trained length: the memory alone; a row whose rope words are the slider's own
//     (`managed`) loses the three rope fields it states (`unset`), so a row that was never stretched
//     reads as one again;
//   - above it, with an extension offered: the memory, `rope.scaling`, `rope.scale` of the smallest
//     offered stop that covers `T`, `rope.original_context`, and each setting the offer lists beside
//     them (Strata's cache window);
//   - a row whose rope words are the person's own (`custom`), an unknown word, no offer: the memory
//     alone, and the words are never touched.
// Pure.
import type { ContextReach, KnobEdit, ProfilePreview, ReachBasis, ReachStop } from '../../api/preview';
import { KNOB, availability, valueOf } from './knobs';

/** The three profile fields of a rope scaling, in the order the extension writes them. */
export const ROPE_FIELDS = [KNOB.ropeScaling, 'rope.scale', KNOB.ropeOriginal] as const;

/** The extension of a model on its engine, as the window may use it. */
export interface Extension {
  /** The word for `rope.scaling`. */
  readonly method: 'yarn';
  /** The value for `rope.original_context`: the length the correction starts from. */
  readonly original: number;
  /** The last stop; the exact-size field's ceiling. */
  readonly max: number;
  /** The stops past the trained length, ascending, each with the text for `rope.scale`. */
  readonly stops: readonly ReachStop[];
  /** Who says it works. */
  readonly basis: ReachBasis;
  /** Whether the source states the factor of each stop; `false`: the factor is worked out by the library. */
  readonly scaleStated: boolean;
  /** The address of the source, shown as text. */
  readonly source: string;
  /** Settings written beside an extended size. */
  readonly companions: readonly KnobEdit[];
}

/** How the row's own rope words stand to the product; a word nobody knows reads as `custom`. */
export type RowWord = 'none' | 'managed' | 'custom';

/** The reach of a preview, or `null` when the model file states no length (the window then behaves as before). */
export function reachOf(preview: ProfilePreview | null): ContextReach | null {
  const reach = preview?.context_reach ?? null;
  return reach !== null && reach.trained_tokens > 0 ? reach : null;
}

export function rowWordOf(reach: ContextReach | null): RowWord {
  if (reach === null) return 'custom';
  return reach.row === 'none' || reach.row === 'managed' ? reach.row : 'custom';
}

/** Whether the engine takes all three rope fields as typed edits: declared, and not locked. */
function ropeOpen(preview: ProfilePreview): boolean {
  return ROPE_FIELDS.every((field) => {
    const gate = availability(preview, field);
    return gate.kind === 'editable' || gate.kind === 'raw';
  });
}

/**
 * The extension `preview` offers, or `null`: no table entry for the model on this engine, a method
 * or a basis this build does not know, no stop past the trained length, a row whose rope words are
 * the person's own, or an engine that does not take the three fields as typed edits. The stops are
 * the library's, ascending and above the trained length; the window adds none.
 */
export function extensionOf(preview: ProfilePreview | null): Extension | null {
  const reach = reachOf(preview);
  const offer = reach?.extension ?? null;
  if (preview === null || reach === null || offer === null) return null;
  if (rowWordOf(reach) === 'custom' || offer.method !== 'yarn' || offer.basis === 'unknown') return null;
  const stops = offer.stops
    .filter((stop) => stop.tokens > reach.trained_tokens && stop.scale.trim() !== '')
    .sort((a, b) => a.tokens - b.tokens);
  const last = stops.at(-1);
  if (last === undefined || !ropeOpen(preview)) return null;
  return {
    method: offer.method,
    original: offer.original_context,
    max: Math.max(offer.max_tokens, last.tokens),
    stops,
    basis: offer.basis,
    scaleStated: offer.scale_stated,
    source: offer.source,
    companions: offer.companions.filter((companion) => companion.field !== '' && companion.value !== ''),
  };
}

/** The stop that covers `tokens`: the smallest offered one that is at least as long, else the last. */
export function stopFor(extension: Extension, tokens: number): ReachStop | null {
  return extension.stops.find((stop) => stop.tokens >= tokens) ?? extension.stops.at(-1) ?? null;
}

/** What a memory comes to as an edit of the row: the typed edits to send and the fields that leave it. */
export interface ContextChange {
  readonly edits: readonly KnobEdit[];
  readonly unset: readonly string[];
}

/**
 * The edits of putting the memory of `saved` (the preview of what is saved) at `tokens` per slot.
 * `saved` also says which rope fields the row states, so only those leave when an extension is taken
 * back.
 */
export function contextChange(saved: ProfilePreview | null, tokens: number): ContextChange {
  const memory: KnobEdit = { field: KNOB.context, value: String(tokens) };
  const reach = reachOf(saved);
  if (reach === null) return { edits: [memory], unset: [] };
  if (tokens <= reach.trained_tokens) {
    const stated = ROPE_FIELDS.filter((field) => valueOf(saved, field) !== null);
    return { edits: [memory], unset: rowWordOf(reach) === 'managed' ? stated : [] };
  }
  const extension = extensionOf(saved);
  const stop = extension === null ? null : stopFor(extension, tokens);
  if (extension === null || stop === null) return { edits: [memory], unset: [] };
  const rope: readonly KnobEdit[] = [
    { field: KNOB.ropeScaling, value: extension.method },
    { field: 'rope.scale', value: stop.scale },
    { field: KNOB.ropeOriginal, value: String(extension.original) },
  ];
  return { edits: [memory, ...rope, ...extension.companions], unset: [] };
}

/** `preview` with no extension on offer: the page that must not stretch a model (the setup wizard's memory step). */
export function withoutExtension(preview: ProfilePreview | null): ProfilePreview | null {
  const reach = reachOf(preview);
  if (preview === null || reach === null) return preview;
  return reach.extension === null ? preview : { ...preview, context_reach: { ...reach, extension: null } };
}

/** Whether `tokens` is in the extended zone: above the length the model was trained for. */
export function inZone(reach: ContextReach | null, tokens: number): boolean {
  return reach !== null && tokens > reach.trained_tokens;
}

/** The slider's ceiling: the larger of what the row is set up for and the end of the extension. */
export function ceilingWith(preview: ProfilePreview | null, extension: Extension | null): number | null {
  const own = preview?.max_context?.tokens ?? null;
  if (extension === null) return own;
  return own === null ? extension.max : Math.max(own, extension.max);
}
