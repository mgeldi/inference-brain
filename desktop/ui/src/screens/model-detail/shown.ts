// What the four controls of the Simple view show, worked out in one place from the row, the preview of
// what is saved and what is staged. The rule that holds for all of them: a control shows the state
// its row really has, or says it cannot tell. It never shows a default for a setting it cannot change
// (the smallest stop, the first option, the value an editable control would start at), so this
// function is also what the tests put every combination of "can be changed" and "has a value"
// through. Pure.
import type { ModelRow, VisionOffer } from '../../api';
import type { ProfilePreview } from '../../api/preview';
import { presetOf, thinkingReading, type PresetId, type ThinkingId } from './choices';
import { configuredContext, indexOfStop, stopsFor, tokensOf } from './context';
import { availability, KNOB, valueOf, type Availability } from './knobs';
import { known, type Reading } from './reading';
import { isMemoryField, type Staged } from './staging';
import { visionOf, type VisionState } from './vision';

export interface ShownInput {
  readonly row: ModelRow;
  /** The preview of what is saved. */
  readonly baseline: ProfilePreview | null;
  /** The preview whose gates the controls follow. */
  readonly gated: ProfilePreview | null;
  /** The preview the controls read their values from. */
  readonly reading: ProfilePreview | null;
  readonly staged: Staged;
  /** What the images switch stands on (`vision` of the product's model summary); `null` where the service says none. */
  readonly offer?: VisionOffer | null;
  /** The memory the running launch has, when this model runs. */
  readonly launchMemory: number | null;
  /** What the model file says of its MTP head (`null`: the library could not read it). The presets are built for it. */
  readonly mtpHead: boolean | null;
  /** The longest memory the model reads as the row sets it up (`max_context` of the preview); `null`: unknown. */
  readonly ceiling?: number | null;
  /** The stops of the extension on offer past the length the model was trained for (`reach.ts`). */
  readonly offered?: readonly number[];
}

export interface Shown {
  /** The memory the row has, whether the slider can move it or not. */
  readonly savedContext: number | null;
  /** The memory shown: where the slider was moved to, else what the row has. */
  readonly shownContext: number | null;
  readonly stops: readonly number[];
  /** The stop of `shownContext`; `null` for a row that states no memory. */
  readonly contextIndex: number | null;
  readonly contextAvailability: Availability;
  readonly preset: PresetId | null;
  readonly vision: VisionState;
  readonly thinking: Reading<ThinkingId | null>;
}

export function shownOf({ row, baseline, gated, reading, staged, offer = null, launchMemory, mtpHead, ceiling = null, offered = [] }: ShownInput): Shown {
  const savedContext = configuredContext(row, baseline);
  const stops = stopsFor([savedContext, launchMemory, staged.context], ceiling, offered);
  const shownContext = staged.context ?? savedContext;
  return {
    savedContext,
    shownContext,
    stops,
    contextIndex: shownContext === null ? null : indexOfStop(stops, shownContext),
    contextAvailability: availability(gated, KNOB.context),
    preset: staged.clearPreset ? null : (staged.preset ?? presetOf(reading, mtpHead)),
    vision: visionOf(row.vision, offer, staged.vision, row.backend_kind),
    thinking: staged.thinking === null ? thinkingReading(reading) : known(staged.thinking),
  };
}

/** A figure of the launch that the memory bounds and that the row states above the bound, so that it follows the memory. */
export interface Follower {
  /** `answer`: the length of a reply when a request names none. `window`: the part of the cache kept on the GPU. */
  readonly name: 'answer' | 'window';
  /** What the launch carries: the bound. */
  readonly tokens: number;
}

const FOLLOWERS: readonly (readonly [string, Follower['name']])[] = [
  [KNOB.answerLimit, 'answer'],
  [KNOB.residentWindow, 'window'],
];

/**
 * Whether the preview states `field` for the memory it was asked for: the memory itself, what goes
 * with an extension of it (the rope fields, the cache window), and the figures that follow it. The
 * answer of the estimate for another memory moves these knobs and no other.
 */
export function movesWithMemory(field: string): boolean {
  return isMemoryField(field) || FOLLOWERS.some(([name]) => name === field);
}

/** The figures `preview` says follow the memory, with the figure each one carries at this memory. */
export function followersOf(preview: ProfilePreview | null): readonly Follower[] {
  return FOLLOWERS.flatMap(([field, name]) => {
    const knob = preview?.knobs.find((candidate) => candidate.name === field);
    const tokens = tokensOf(knob?.value ?? null);
    return knob?.follows_memory === true && tokens !== null ? [{ name, tokens }] : [];
  });
}

/**
 * What the memory and the row's rope scaling say of each other, where `preview` can say it. Beyond:
 * the memory is more than the model reads as it is set up. Unneeded: the row stretches the model
 * (rope scaling, with the length it stretches from) and the memory is within that length, where the
 * stretch is not needed and changes the answers a little. The stops of the slider do not move the
 * scaling, so a person who lowers a stretched row's memory is told, and is sent to Expert.
 */
export interface MemoryNote {
  readonly kind: 'beyond' | 'unneeded';
  readonly tokens: number;
}

/**
 * The preview that is in view, for the memory shown: `preview` while it answers for that memory, and
 * `null` while the answer for a staged memory is still on its way (the one in view is then for the
 * saved memory and says nothing of this one: an extended size would read as "more than the model
 * reads" until the rope fields that stretch it are previewed).
 */
export function answeringFor(preview: ProfilePreview | null, memory: number | null): ProfilePreview | null {
  const asked = tokensOf(valueOf(preview, KNOB.context));
  return asked !== null && memory !== null && asked !== memory ? null : preview;
}

export function memoryNoteOf(preview: ProfilePreview | null, memory: number | null): MemoryNote | null {
  if (preview === null || memory === null) return null;
  const ceiling = preview.max_context?.tokens ?? 0;
  if (ceiling > 0 && memory > ceiling) return { kind: 'beyond', tokens: ceiling };
  const scaling = valueOf(preview, KNOB.ropeScaling);
  const from = tokensOf(valueOf(preview, KNOB.ropeOriginal));
  const stretched = scaling !== null && scaling !== 'none' && scaling !== 'off';
  return stretched && from !== null && memory <= from ? { kind: 'unneeded', tokens: from } : null;
}
