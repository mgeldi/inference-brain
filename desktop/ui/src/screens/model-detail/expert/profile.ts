// The typed profile the Expert view edits, read from the preview and written as typed edits: where
// the weights go, the cache precision, speculative decoding, the slots, the reasoning budget, the
// sampling set and the projector. Each row of the page owns some knobs by name; a row is as free as
// its knobs are (editable, locked with the library's reason, or held by a raw argument). The words
// of the values are the profile's own (`docs/configuration.md#modelsprofile`); the engine's spelling
// of them is the library's business, and a value it refuses comes back as its words.
//
// Pure: a test reads every mapping over synthetic previews.
import type { KnobEdit, KnobState, ProfilePreview } from '../../../api/preview';
import { isLiftCode } from '../liftWords';
import { KNOB, valueOf } from '../knobs';

/** The knobs only the Expert view edits (the others are `KNOB` of the Simple view). */
export const X = {
  gpuLayers: 'placement.gpu_layers',
  moeInRam: 'placement.moe_experts_in_ram',
  offloadRules: 'placement.offload_rules',
  slots: 'slots',
  slotPolicy: 'slot_policy',
  draftModel: 'speculative.model',
  samplingPreset: 'sampling.preset',
  temperature: 'sampling.temperature',
  topP: 'sampling.top_p',
  topK: 'sampling.top_k',
  minP: 'sampling.min_p',
} as const;

/** The rows of the typed profile, in the order the page draws them. */
export const ROWS = ['placement', 'kv', 'speculative', 'slots', 'reasoning', 'sampling', 'vision'] as const;
export type RowId = (typeof ROWS)[number];

/** The knobs each row owns by name. */
export const ROW_KNOBS: Readonly<Record<RowId, readonly string[]>> = {
  placement: [KNOB.placementMode, X.gpuLayers, X.moeInRam],
  kv: [KNOB.kvK, KNOB.kvV, KNOB.kv],
  speculative: [KNOB.speculativeMode, KNOB.speculativeDepth, X.draftModel],
  slots: [X.slots, X.slotPolicy],
  reasoning: [KNOB.reasoningBudget],
  sampling: [X.samplingPreset, X.temperature, X.topP, X.topK, X.minP],
  vision: [KNOB.vision],
};

/** The knobs a row draws without being gated by them: the Simple view's memory slider and thinking, and the offload rules the placement row lists. */
const SIMPLE_ONLY: readonly string[] = [KNOB.context, KNOB.reasoningMode, X.offloadRules];

/** The fields a staged Simple preset states: choosing a preset takes back the Expert edits of these. */
export const PRESET_FIELDS: readonly string[] = [KNOB.kvK, KNOB.kvV, KNOB.kv, KNOB.speculativeMode, KNOB.speculativeDepth];
/** The fields a staged Simple thinking choice states. */
export const THINKING_FIELDS: readonly string[] = [KNOB.reasoningMode, KNOB.reasoningBudget];

// --- what a row can do -------------------------------------------------------------------------

/** What the window may do with a row, from the gates of its knobs. */
export type RowGate =
  | { readonly kind: 'editable' }
  /** One or more raw arguments state the row's settings and count: the typed controls would be ignored. */
  | { readonly kind: 'raw'; readonly args: readonly string[] }
  /** The library refuses a typed edit: `reason` is its sentence, `link` says where to go instead, and
   * when the gate carries a code this build words, `code` is that stable kind with `field` and
   * `option`, the names its words fill. */
  | { readonly kind: 'locked'; readonly reason: string; readonly link: string; readonly code?: string; readonly field?: string | null; readonly option?: string | null }
  /** The engine declares no such setting. */
  | { readonly kind: 'absent' }
  /** There is no preview yet. */
  | { readonly kind: 'unread' };

function knobsOf(preview: ProfilePreview, names: readonly string[]): readonly KnobState[] {
  return preview.knobs.filter((knob) => names.includes(knob.name));
}

export function rowGate(preview: ProfilePreview | null, names: readonly string[]): RowGate {
  if (preview === null) return { kind: 'unread' };
  const knobs = knobsOf(preview, names);
  if (knobs.length === 0) return { kind: 'absent' };
  const args = knobs.flatMap((knob) => (knob.gate.state === 'set_by_raw' ? [knob.gate.arg] : []));
  if (args.length > 0) return { kind: 'raw', args: [...new Set(args)] };
  const locked = knobs.find((knob) => knob.gate.state === 'locked');
  if (locked?.gate.state === 'locked') {
    const { reason, link, code, field, option } = locked.gate;
    // The code rides along only where the window words it: a gate that carries none stays the plain
    // sentence it always was.
    return code !== undefined && isLiftCode(code) ? { kind: 'locked', reason, link, code, field, option } : { kind: 'locked', reason, link };
  }
  return { kind: 'editable' };
}

/** Whether the engine declares the knob, whatever its state. */
export function declares(preview: ProfilePreview | null, name: string): boolean {
  return preview?.knobs.some((knob) => knob.name === name) ?? false;
}

/**
 * Every locked knob that no row names: the page lists them with their reasons so that none is hidden.
 * A knob the launch does not set and that is locked only because the typed profile has no place for
 * it limits nothing: it is a raw argument like any other, and listing it called eleven settings of a
 * file added a minute earlier "locked" (WIN-215). Nor does one whose value is the engine's own
 * default, which nobody set: the PolyStrata page listed 18 of those for a model with no settings.
 */
export function otherLocked(preview: ProfilePreview | null): readonly KnobState[] {
  if (preview === null) return [];
  const owned = new Set<string>([...ROWS.flatMap((row) => ROW_KNOBS[row]), ...SIMPLE_ONLY]);
  return preview.knobs.filter((knob) => {
    if (owned.has(knob.name) || knob.gate.state !== 'locked') return false;
    const set = knob.value !== null && knob.source !== 'default' && knob.source !== null;
    return set || knob.gate.code !== 'no_typed_form';
  });
}

/** The knob `name` when the engine locks it, for a line that says why. */
export function lockedKnob(preview: ProfilePreview | null, name: string): KnobState | null {
  const knob = preview?.knobs.find((candidate) => candidate.name === name);
  return knob?.gate.state === 'locked' ? knob : null;
}

// --- placement ---------------------------------------------------------------------------------

export const PLACEMENTS = ['fit', 'gpu', 'layers', 'experts'] as const;
export type Placement = (typeof PLACEMENTS)[number];

const WHOLE = /^\d+$/;

/** The placement the launch has, or `null` when it is none of the four (a set that matches no choice). */
export function placementOf(preview: ProfilePreview | null): Placement | null {
  if (preview === null) return null;
  const mode = valueOf(preview, KNOB.placementMode);
  const layers = valueOf(preview, X.gpuLayers);
  const experts = valueOf(preview, X.moeInRam);
  if (experts !== null && experts !== '' && experts !== '0') return 'experts';
  if (layers === 'all') return 'gpu';
  if (layers !== null && WHOLE.test(layers)) return 'layers';
  if (mode === 'fit' || (mode === null && (layers === null || layers === 'auto'))) return 'fit';
  return null;
}

/** The layers the launch puts on the GPU, when it states a count. */
export function layersOf(preview: ProfilePreview | null): number | null {
  const layers = valueOf(preview, X.gpuLayers);
  return layers !== null && WHOLE.test(layers) ? Number(layers) : null;
}

/** The layers a first choice of "Layers" starts from when the launch states none. */
export const FIRST_LAYERS = 1;

/** The edits of a placement choice (`layers` is the count of "Layers"). */
export function placementEdits(choice: Placement, layers: number): readonly KnobEdit[] {
  switch (choice) {
    case 'fit':
      return [{ field: KNOB.placementMode, value: 'fit' }];
    case 'gpu':
      return [
        { field: KNOB.placementMode, value: 'manual' },
        { field: X.gpuLayers, value: 'all' },
      ];
    case 'layers':
      return [
        { field: KNOB.placementMode, value: 'manual' },
        { field: X.gpuLayers, value: String(layers) },
      ];
    case 'experts':
      return [
        { field: KNOB.placementMode, value: 'manual' },
        { field: X.moeInRam, value: 'all' },
      ];
  }
}

// --- the cache precision -----------------------------------------------------------------------

/** The cache types every llama.cpp build has; a build with more says so in the facts. */
export const COMMON_KV_TYPES: readonly string[] = ['f16', 'q8_0', 'q4_0'];

export interface KvValue {
  /** The type both sides have, or `null` when K and V differ or are unset. */
  readonly both: string | null;
  readonly k: string | null;
  readonly v: string | null;
}

/** The cache precision the launch has. An engine with one type for both has it as `kv`. */
export function kvOf(preview: ProfilePreview | null): KvValue {
  const one = valueOf(preview, KNOB.kv);
  const k = valueOf(preview, KNOB.kvK) ?? one;
  const v = valueOf(preview, KNOB.kvV) ?? one;
  return { both: k !== null && k === v ? k : null, k, v };
}

/** The edits that give both sides of the cache `type`; an engine with one type takes the one edit. */
export function kvEdits(preview: ProfilePreview | null, type: string): readonly KnobEdit[] {
  if (!declares(preview, KNOB.kvK) && declares(preview, KNOB.kv)) return [{ field: KNOB.kv, value: type }];
  return [
    { field: KNOB.kvK, value: type },
    { field: KNOB.kvV, value: type },
  ];
}

// --- speculative decoding ----------------------------------------------------------------------

export const SPECULATIVE = ['off', 'mtp', 'draft', 'ngram'] as const;
export type Speculative = (typeof SPECULATIVE)[number];

/** The profile's word for what an engine reports (`draft-mtp` is `mtp`). */
export function speculativeOf(preview: ProfilePreview | null): Speculative | null {
  const value = valueOf(preview, KNOB.speculativeMode);
  if (value === null) return 'off';
  const word = value.trim().toLowerCase();
  if (word === 'off' || word === 'none') return 'off';
  if (word === 'mtp' || word === 'draft-mtp') return 'mtp';
  if (word === 'draft' || word === 'draft-simple') return 'draft';
  if (word === 'ngram' || word === 'ngram-mod') return 'ngram';
  return null;
}

/** The tokens drafted per step, when the launch states them. */
export function depthOf(preview: ProfilePreview | null): number | null {
  const value = valueOf(preview, KNOB.speculativeDepth);
  return value !== null && WHOLE.test(value) ? Number(value) : null;
}

/**
 * Whether the draft tokens per step act on this engine and file, so the page offers them at all
 * (WIN-247). An engine with methods to choose drafts only in a method that drafts (MTP, a draft
 * model). One without (Strata, PolyStrata) drafts with what it has: the file's MTP head (`mtpHead`
 * not `false`), a draft model the launch states, or a depth the launch already states. An engine
 * that declares a draft-model setting (PolyStrata) has nothing else to draft with, so a file without
 * a head leaves the depth nothing to act on; one that declares none (Strata) looks ahead by prompt
 * lookup at that depth, head or not.
 */
export function depthActs(preview: ProfilePreview | null, mode: Speculative | null, mtpHead: boolean | null): boolean {
  if (declares(preview, KNOB.speculativeMode)) return mode === 'mtp' || mode === 'draft';
  if (mtpHead !== false || depthOf(preview) !== null) return true;
  return !declares(preview, X.draftModel) || valueOf(preview, X.draftModel) !== null;
}

/** The depth a choice starts with when the launch states none. */
export const FIRST_DEPTH = 3;
export const MAX_DEPTH = 16;
export const MAX_LAYERS = 512;
export const MAX_SLOTS = 16;

export function speculativeEdits(mode: Speculative): readonly KnobEdit[] {
  return [{ field: KNOB.speculativeMode, value: mode }];
}

// --- the slots and the reasoning budget --------------------------------------------------------

export function slotsOf(preview: ProfilePreview | null): number | null {
  const value = valueOf(preview, X.slots);
  return value !== null && WHOLE.test(value) ? Number(value) : null;
}

/** The memory one slot has, in tokens: the typed figure is per slot. */
export function perSlotOf(preview: ProfilePreview | null): number | null {
  const value = valueOf(preview, KNOB.context);
  return value !== null && WHOLE.test(value) ? Number(value) : null;
}

export const SLOT_POLICIES = ['split_evenly', 'shared_pool', 'replicated'] as const;
export type SlotPolicy = (typeof SLOT_POLICIES)[number];

export function slotPolicyOf(preview: ProfilePreview | null): SlotPolicy | null {
  const value = valueOf(preview, X.slotPolicy);
  return SLOT_POLICIES.find((policy) => policy === value) ?? null;
}

/** The words a reasoning budget may be: a count of tokens, or `unlimited`. */
export const UNLIMITED = 'unlimited';

/** Whether `text` is a budget the profile takes: a whole number or `unlimited`. */
export function isBudget(text: string): boolean {
  const word = text.trim().toLowerCase();
  return WHOLE.test(word) || word === UNLIMITED;
}

export function budgetOf(preview: ProfilePreview | null): string | null {
  const value = valueOf(preview, KNOB.reasoningBudget);
  if (value === null) return null;
  return value === '-1' ? UNLIMITED : value;
}

// --- sampling ----------------------------------------------------------------------------------

/** The sampling values the launch has as `name value`, named the way the engine's options are (`temp`, `top_p`), in the order the profile lists them. */
export function samplingValues(preview: ProfilePreview | null): readonly { readonly name: string; readonly value: string }[] {
  if (preview === null) return [];
  const names: readonly (readonly [string, string])[] = [
    [X.temperature, 'temp'],
    [X.topP, 'top_p'],
    [X.topK, 'top_k'],
    [X.minP, 'min_p'],
  ];
  return names.flatMap(([field, name]) => {
    const value = valueOf(preview, field);
    return value === null ? [] : [{ name, value }];
  });
}

// --- staging -----------------------------------------------------------------------------------

/** The staged Expert edits with `edits` added: a field staged again takes the later value. */
export function withExpertEdits(staged: Readonly<Record<string, string>>, edits: readonly KnobEdit[]): Readonly<Record<string, string>> {
  const next: Record<string, string> = { ...staged };
  for (const edit of edits) next[edit.field] = edit.value;
  return next;
}

/** `staged` without the fields in `fields`. */
export function withoutFields(staged: Readonly<Record<string, string>>, fields: readonly string[]): Readonly<Record<string, string>> {
  return Object.fromEntries(Object.entries(staged).filter(([field]) => !fields.includes(field)));
}

/** `preview` with the staged Expert values in place of the launch's: what the controls show before the preview answers. */
export function withStaged(preview: ProfilePreview | null, staged: Readonly<Record<string, string>>): ProfilePreview | null {
  if (preview === null || Object.keys(staged).length === 0) return preview;
  return {
    ...preview,
    knobs: preview.knobs.map((knob) => {
      const value = staged[knob.name];
      return value === undefined ? knob : { ...knob, value };
    }),
  };
}
