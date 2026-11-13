// The three choices of the Simple view that are not a number: the preset, the picture reader and
// the thinking. Each is a small bundle of typed knobs of the profile, and each is read back from the
// values the launch has, so a row that was set by hand shows "Custom" and not a choice it does not
// have. A choice that the engine cannot take (the knob is absent, locked, or held by a raw
// argument) is not offered, with the library's own reason.
//
// The bundles are written in llama.cpp's words (a K and a V type for the cache, `mtp` for the
// draft head). Other engines declare other knobs, so a bundle that needs one they lack is simply not
// available there and says why; extending a bundle to another engine is a table row, not a change of
// the page (the thinking of an engine that takes a level is one: `THINKING_BY_LEVEL`). The daemon
// has no "preset" of its own for these (its launch presets are argument lists).
//
// The presets are built for the model file: every function of the preset choice is asked with
// `mtpHead`, what the library reads of the model's weights (`api/expert.ts`). A file that carries
// the MTP head is looked ahead with in all three presets, each at its own depth; a file that has no
// head, and a file the library could not read, get the look-ahead in none of them, because asking
// llama.cpp for a head the weights do not hold ends the start of the model.
//
// What each choice shows is a `Reading` (`reading.ts`): the state the row has, or "cannot tell".
// A control that cannot be changed is drawn from the same reading, so it can never show a default
// that the row does not have.
import type { KnobEdit, ProfilePreview } from '../../api/preview';
import { availability, KNOB, knobNamed, thinkingIsLevel, valueOf, visionFlagOf, type Availability } from './knobs';
import { known, UNKNOWN, type Reading } from './reading';

export const PRESET_IDS = ['quality', 'balanced', 'speed'] as const;
export type PresetId = (typeof PRESET_IDS)[number];

export const THINKING_IDS = ['off', 'short', 'thorough'] as const;
export type ThinkingId = (typeof THINKING_IDS)[number];

/** The budget of "short" thinking, in tokens: the figure the expert field shows for it. */
export const SHORT_THINKING_TOKENS = '8192';
/**
 * The most draft tokens per step Quality asks for with an MTP head: the smallest draft that still
 * speeds the answer up, and the one that costs the least memory. Quality keeps its full-precision
 * cache, which is the memory its answers are worth.
 */
const QUALITY_DRAFT = '2';
/** The most draft tokens per step the Balanced preset asks for, and the Speed preset. */
const BALANCED_DRAFT = '3';
const SPEED_DRAFT = '5';

const KV_FULL = 'f16';
const KV_SMALL = 'q8_0';

/**
 * The three bundles, for a model whose file says `mtpHead` of it.
 *
 * A file that carries the MTP head is looked ahead with in **all three** presets: it costs no
 * answer quality, only memory, and the memory verdict beside the page is what says when the memory
 * does not fit. A file that has no head — and a file the library could not read, which is not the
 * same thing but asks for the same care — gets no MTP mode from any preset, because llama.cpp ends
 * the start of a model it cannot draft with (`context type MTP requested but model doesn't contain
 * MTP layers`). The three then differ in the cache alone, as they did before.
 */
function presetsFor(mtpHead: boolean | null): Readonly<Record<PresetId, readonly KnobEdit[]>> {
  const ahead = mtpHead === true;
  const draft = (depth: string): readonly KnobEdit[] =>
    ahead
      ? [
          { field: KNOB.speculativeMode, value: 'mtp' },
          { field: KNOB.speculativeDepth, value: depth },
        ]
      : [{ field: KNOB.speculativeMode, value: 'off' }];
  return {
    quality: [
      { field: KNOB.kvK, value: KV_FULL },
      { field: KNOB.kvV, value: KV_FULL },
      ...draft(QUALITY_DRAFT),
    ],
    balanced: [
      { field: KNOB.kvK, value: KV_SMALL },
      { field: KNOB.kvV, value: KV_SMALL },
      ...draft(BALANCED_DRAFT),
    ],
    speed: [
      { field: KNOB.kvK, value: KV_SMALL },
      { field: KNOB.kvV, value: KV_SMALL },
      ...draft(SPEED_DRAFT),
    ],
  };
}

const THINKING: Readonly<Record<ThinkingId, readonly KnobEdit[]>> = {
  off: [{ field: KNOB.reasoningMode, value: 'off' }],
  short: [
    { field: KNOB.reasoningMode, value: 'on' },
    { field: KNOB.reasoningBudget, value: SHORT_THINKING_TOKENS },
  ],
  thorough: [
    { field: KNOB.reasoningMode, value: 'on' },
    { field: KNOB.reasoningBudget, value: 'unlimited' },
  ],
};

/**
 * The thinking of an engine that takes a level for the requests that name none (Strata's
 * `--reasoning-effort`). "Short" is the engine's `low` and "Thorough" its `xhigh`, the highest,
 * which is what its own profile runs; `high` is read as Thorough too. The levels are instructions
 * the model was trained with and not a count of tokens, which is why the budget of the other
 * bundles has no place here.
 */
const THINKING_BY_LEVEL: Readonly<Record<ThinkingId, readonly KnobEdit[]>> = {
  off: [{ field: KNOB.reasoningMode, value: 'off' }],
  short: [{ field: KNOB.reasoningMode, value: 'low' }],
  thorough: [{ field: KNOB.reasoningMode, value: 'xhigh' }],
};

/** The bundles of the thinking choice for the engine of `preview`. */
function thinkingBundle(preview: ProfilePreview | null, id: ThinkingId): readonly KnobEdit[] {
  return thinkingIsLevel(preview) ? THINKING_BY_LEVEL[id] : THINKING[id];
}

/** The edits a choice is, or why the engine cannot take it (the first knob that stops it). */
export type Offer =
  | { readonly ok: true; readonly edits: readonly KnobEdit[] }
  | { readonly ok: false; readonly why: Exclude<Availability, { kind: 'editable' }>; readonly knob: string };

function offer(preview: ProfilePreview | null, bundle: readonly KnobEdit[]): Offer {
  for (const edit of bundle) {
    const gate = availability(preview, edit.field);
    if (gate.kind !== 'editable') return { ok: false, why: gate, knob: edit.field };
  }
  return { ok: true, edits: bundle };
}

export function presetOffer(preview: ProfilePreview | null, id: PresetId, mtpHead: boolean | null): Offer {
  return offer(preview, presetsFor(mtpHead)[id]);
}

export function thinkingOffer(preview: ProfilePreview | null, id: ThinkingId): Offer {
  return offer(preview, thinkingBundle(preview, id));
}

/** The vision switch: on is `auto` (the row's projector, when it has one), off is `off`. */
export function visionOffer(preview: ProfilePreview | null, on: boolean): Offer {
  return offer(preview, [{ field: KNOB.vision, value: on ? 'auto' : 'off' }]);
}

/** A value as the launch reports it, in the word a bundle uses: `draft-mtp` is `mtp`, and an effort of `none` is `off`. */
export function plain(field: string, value: string | null): string | null {
  if (value === null) return null;
  const word = value.trim().toLowerCase();
  if (field === KNOB.speculativeMode && word === 'draft-mtp') return 'mtp';
  if (field === KNOB.speculativeMode && word === 'none') return 'off';
  if (field === KNOB.reasoningMode && word === 'none') return 'off';
  return word;
}

/** Whether the launch has every value of `bundle` (a field the bundle leaves out is not looked at). */
function matches(preview: ProfilePreview | null, bundle: readonly KnobEdit[]): boolean {
  return bundle.every((edit) => plain(edit.field, valueOf(preview, edit.field)) === plain(edit.field, edit.value));
}

/** The preset a launch is, for a model whose file says `mtpHead` of it, or `null` for a launch that is none. */
export function presetOf(preview: ProfilePreview | null, mtpHead: boolean | null): PresetId | null {
  const presets = presetsFor(mtpHead);
  // Without MTP, Speed and Balanced are identical. Use Balanced as their stable name.
  const order = mtpHead === true ? [...PRESET_IDS].reverse() : PRESET_IDS;
  return order.find((id) => matches(preview, presets[id])) ?? null;
}

/** Whether none of the knobs the presets state is set: the engine's own defaults, not a custom choice. */
export function presetsUnset(preview: ProfilePreview | null, mtpHead: boolean | null): boolean {
  const fields = new Set(PRESET_IDS.flatMap((id) => presetsFor(mtpHead)[id].map((edit) => edit.field)));
  return [...fields].every((field) => {
    const knob = knobNamed(preview, field);
    return knob?.value == null || knob.source === 'default';
  });
}

/**
 * Whether "No preset" can take the launch back to the engine's own values: a field the presets state
 * is set in the row's typed profile, and none is held by a raw argument (taking the profile's fields
 * out would leave that one in place). WIN-226.
 */
export function presetsClearable(preview: ProfilePreview | null, mtpHead: boolean | null): boolean {
  const fields = new Set(PRESET_IDS.flatMap((id) => presetsFor(mtpHead)[id].map((edit) => edit.field)));
  const knobs = [...fields].map((field) => knobNamed(preview, field)).filter((knob) => knob?.value != null);
  return knobs.some((knob) => knob?.source === 'row') && knobs.every((knob) => knob?.source !== 'raw');
}

/** The level an engine's own word is read as; a word between the two (`medium`) is a custom one. */
function levelOf(word: string | null): ThinkingId | null {
  if (word === 'none' || word === 'off') return 'off';
  if (word === 'low') return 'short';
  if (word === 'high' || word === 'xhigh') return 'thorough';
  return null;
}

export function thinkingOf(preview: ProfilePreview | null): ThinkingId | null {
  const mode = plain(KNOB.reasoningMode, valueOf(preview, KNOB.reasoningMode));
  const budget = plain(KNOB.reasoningBudget, valueOf(preview, KNOB.reasoningBudget));
  if (mode === 'off') return 'off';
  if (mode !== null && mode !== 'on' && mode !== 'auto') return null;
  if (budget === SHORT_THINKING_TOKENS) return 'short';
  if (budget === null || budget === 'unlimited' || budget === '-1') return 'thorough';
  return null;
}

/** Whether every knob the thinking choice writes can take an edit. */
function thinkingOpen(preview: ProfilePreview | null): boolean {
  return THINKING_IDS.every((id) => offer(preview, thinkingBundle(preview, id)).ok);
}

/**
 * The thinking the row has. `known(null)` is a row that sets none of it (the model decides, or a
 * value that is between the choices); `unknown` is an engine with no thinking setting at all, which
 * has no state to show. The state of a knob the window cannot change is what its row states and
 * nothing more: a row that sets nothing is not "Thorough" because that is what an editable one
 * would show.
 */
export function thinkingReading(preview: ProfilePreview | null): Reading<ThinkingId | null> {
  if (preview === null) return UNKNOWN;
  if (thinkingIsLevel(preview)) return known(levelOf(valueOf(preview, KNOB.reasoningMode)));
  const stated = [KNOB.reasoningMode, KNOB.reasoningBudget].map((name) => knobNamed(preview, name));
  if (stated.every((knob) => knob === undefined)) return UNKNOWN;
  const nothing = stated.every((knob) => knob?.value === undefined || knob.value === null);
  if (nothing && !thinkingOpen(preview)) return known(null);
  return known(thinkingOf(preview));
}

/** Whether the picture reader is on: anything but an explicit `off`. */
export function visionOn(preview: ProfilePreview | null): boolean {
  return plain(KNOB.vision, valueOf(preview, KNOB.vision)) !== 'off';
}

/**
 * Whether the picture reader is on, as far as the preview says. An engine whose reader is a flag of
 * the row's arguments is on when the flag is there and off when it is not, which the preview reads
 * though no setting can change it; an engine with neither is `unknown`.
 */
export function visionReading(preview: ProfilePreview | null): Reading<boolean> {
  if (preview === null) return UNKNOWN;
  if (knobNamed(preview, KNOB.vision) !== undefined) return known(visionOn(preview));
  const flag = visionFlagOf(preview);
  return flag === undefined ? UNKNOWN : known(flag.value === 'on');
}

/**
 * The fields the choices touch, so that a test can say a choice moved nothing else. The presets are
 * asked for both kinds of file: the depth a model with the head gets is a field of the choice even
 * where this row's file has no head.
 */
export const CHOICE_FIELDS: readonly string[] = [
  ...new Set([
    ...PRESET_IDS.flatMap((id) => [...presetsFor(true)[id], ...presetsFor(false)[id]]),
    ...THINKING_IDS.flatMap((id) => THINKING[id]),
  ].map((edit) => edit.field)),
];
