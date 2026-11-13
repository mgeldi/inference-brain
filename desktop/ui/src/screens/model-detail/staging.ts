// What the person has changed on the page and not applied yet, and the typed edits it comes to.
// Only a change from what the catalog states counts: a slider dragged back to where it started, or a
// choice that is the one already made, is no edit and no pending change.
import type { KnobEdit, ProfilePreview } from '../../api/preview';
import { plain, presetOffer, thinkingOffer, visionOffer, type PresetId, type ThinkingId } from './choices';
import { KNOB, knobNamed, valueOf } from './knobs';

export interface Staged {
  /** Tokens per slot, or `null` while the slider is where the catalog has it. */
  readonly context: number | null;
  readonly preset: PresetId | null;
  /** "No preset": the preset's fields leave the row's typed profile, so the engine's own values apply (WIN-226). */
  readonly clearPreset: boolean;
  readonly vision: boolean | null;
  readonly thinking: ThinkingId | null;
  /** "Move the rest to system memory": the engine fits the model to the memory it finds. */
  readonly placeRest: boolean;
  /** The Expert view's typed edits by field; they come after the Simple choices, so a field named twice has the Expert value. */
  readonly expert: Readonly<Record<string, string>>;
  /** The raw arguments while they differ from what is saved (the tokens of the field); `null` while they do not. */
  readonly args: readonly string[] | null;
  /** The exact memory size as it is being typed, while it is not yet the page's memory (`context`); `null` otherwise. */
  readonly contextText: string | null;
  /** The text of the name field while it is being edited; `null` while it is as saved. */
  readonly nameText: string | null;
  /** The text of the field of the names an app may send, while it is being edited; `null` while it is as saved. */
  readonly aliasText: string | null;
}

export const NOTHING_STAGED: Staged = {
  context: null,
  preset: null,
  clearPreset: false,
  vision: null,
  thinking: null,
  placeRest: false,
  expert: {},
  args: null,
  contextText: null,
  nameText: null,
  aliasText: null,
};

/** The word `fit` of `placement.mode`: the server fits the model to memory itself. */
export const PLACEMENT_FIT = 'fit';

/**
 * Whether `edit` changes what the catalog states. A value a raw argument states is not the
 * profile's: typing the same value into the profile is a change (it moves the setting out of the
 * arguments), so it counts.
 */
function changed(baseline: ProfilePreview | null, edit: KnobEdit): boolean {
  if (knobNamed(baseline, edit.field)?.source === 'raw') return true;
  return plain(edit.field, valueOf(baseline, edit.field)) !== plain(edit.field, edit.value);
}

function offered(edits: readonly KnobEdit[] | null): readonly KnobEdit[] {
  return edits ?? [];
}

/** The edits of a bundle, or nothing when the engine cannot take it. */
function editsOfOffer(offer: ReturnType<typeof presetOffer>): readonly KnobEdit[] | null {
  return offer.ok ? offer.edits : null;
}

/**
 * The typed edits the staged changes come to, against `baseline` (the preview of no edit) and for a
 * model whose file says `mtpHead` of it: the preset bundle is the one that file can run, so a model
 * without the MTP head never stages the look-ahead the preset of a model with one would.
 */
export function editsOf(staged: Staged, baseline: ProfilePreview | null, mtpHead: boolean | null): readonly KnobEdit[] {
  const all: KnobEdit[] = [];
  if (staged.context !== null) all.push({ field: KNOB.context, value: String(staged.context) });
  if (staged.preset !== null) all.push(...offered(editsOfOffer(presetOffer(baseline, staged.preset, mtpHead))));
  if (staged.vision !== null) all.push(...offered(editsOfOffer(visionOffer(baseline, staged.vision))));
  if (staged.thinking !== null) all.push(...offered(editsOfOffer(thinkingOffer(baseline, staged.thinking))));
  if (staged.placeRest) all.push({ field: KNOB.placementMode, value: PLACEMENT_FIT });
  for (const [field, value] of Object.entries(staged.expert)) all.push({ field, value });
  // A field named twice has the last value, in the place of its first mention.
  const last = new Map(all.map((edit) => [edit.field, edit]));
  return [...last.values()].filter((edit) => changed(baseline, edit));
}

export function isStaged(staged: Staged): boolean {
  return (
    staged.context !== null ||
    staged.preset !== null ||
    staged.clearPreset ||
    staged.vision !== null ||
    staged.thinking !== null ||
    staged.placeRest ||
    Object.keys(staged.expert).length > 0 ||
    staged.args !== null ||
    staged.contextText !== null ||
    staged.nameText !== null ||
    staged.aliasText !== null
  );
}

/** The control a pending change belongs to, in the order the page draws them. */
export type ChangeKind = 'context' | 'preset' | 'vision' | 'thinking' | 'placement' | 'expert' | 'raw' | 'name' | 'alias';

/** Which of the two names of the row the person changed (a `null` is no change). */
export interface NamesChanged {
  readonly name: string | null;
  readonly alias: string | null;
}

/**
 * The kinds of change the edits carry, in the page's order, each once. A field the Expert view
 * staged is an Expert change, whichever control it belongs to; the raw arguments are one kind of
 * their own, and so are the two names of the row. `staged` is left out where only the Simple
 * choices are in question.
 */
export function changeKinds(edits: readonly KnobEdit[], staged: Staged = NOTHING_STAGED, names: NamesChanged = { name: null, alias: null }): readonly ChangeKind[] {
  const kinds = new Set<ChangeKind>();
  for (const edit of edits) {
    if (edit.field in staged.expert) kinds.add('expert');
    else if (edit.field === KNOB.context) kinds.add('context');
    else if (edit.field === KNOB.vision) kinds.add('vision');
    else if (edit.field === KNOB.placementMode) kinds.add('placement');
    else if (edit.field.startsWith('reasoning.')) kinds.add('thinking');
    else kinds.add('preset');
  }
  if (staged.clearPreset) kinds.add('preset');
  if (staged.args !== null) kinds.add('raw');
  if (names.name !== null) kinds.add('name');
  if (names.alias !== null) kinds.add('alias');
  const order: readonly ChangeKind[] = ['context', 'preset', 'vision', 'thinking', 'placement', 'expert', 'raw', 'name', 'alias'];
  return order.filter((kind) => kinds.has(kind));
}
