// What the preview says about the knobs this page edits: the names of their fields (the profile's
// own, as `desktop::preview` lists them), whether the window may change each one, and the value the
// launch runs with. Pure: a test reads it over the scenario documents.
import type { KnobState, ProfilePreview } from '../../api/preview';
import { isLiftCode } from './liftWords';

/** The fields of the typed profile that the Simple view reads and writes. */
export const KNOB = {
  context: 'context_per_slot',
  kv: 'kv',
  kvK: 'kv.k',
  kvV: 'kv.v',
  speculativeMode: 'speculative.mode',
  speculativeDepth: 'speculative.depth',
  reasoningMode: 'reasoning.mode',
  reasoningBudget: 'reasoning.budget',
  vision: 'vision.projector',
  /**
   * The picture reader as a flag of the row's arguments (`--vision` of Strata and NInfer): the
   * engine has no typed projector, but the preview still reads whether the flag is there.
   */
  visionFlag: 'enabled',
  placementMode: 'placement.mode',
  /** The length of a reply when a request names none: bounded by the memory, so it can follow it. */
  answerLimit: 'max_output_tokens',
  /** The tokens of the cache kept on the GPU (Strata): within the memory, so it can follow it. */
  residentWindow: 'kv_resident',
  ropeScaling: 'rope.scaling',
  ropeOriginal: 'rope.original_context',
} as const;

/** What the window may do with a knob, as the preview words it. */
export type Availability =
  | { readonly kind: 'editable' }
  /** The engine cannot take a typed edit of it: `reason` is the library's own sentence, and when the
   * gate carries a code this build words, `code` is that stable kind with `field` and `option`, the
   * names its words fill. */
  | { readonly kind: 'locked'; readonly reason: string; readonly code?: string; readonly field?: string | null; readonly option?: string | null }
  /** A raw argument of the row states it and counts: the typed control would be ignored. */
  | { readonly kind: 'raw'; readonly arg: string }
  /** The engine declares no such knob. */
  | { readonly kind: 'absent' };

export function knobNamed(preview: ProfilePreview | null, name: string): KnobState | undefined {
  return preview?.knobs.find((knob) => knob.name === name);
}

export function availability(preview: ProfilePreview | null, name: string): Availability {
  const knob = knobNamed(preview, name);
  if (knob === undefined) return { kind: 'absent' };
  switch (knob.gate.state) {
    case 'editable':
      return { kind: 'editable' };
    case 'locked': {
      const { reason, code, field, option } = knob.gate;
      // The code rides along only where the window words it, so a gate that carries none stays the
      // plain sentence it always was.
      return code !== undefined && isLiftCode(code) ? { kind: 'locked', reason, code, field, option } : { kind: 'locked', reason };
    }
    case 'set_by_raw':
      return { kind: 'raw', arg: knob.gate.arg };
  }
}

/** The knob that reads the picture-reader flag of an engine whose projector is not in the profile. */
export function visionFlagOf(preview: ProfilePreview | null): KnobState | undefined {
  const knob = knobNamed(preview, KNOB.visionFlag);
  return knob?.knob === 'vision' ? knob : undefined;
}

/**
 * Whether the engine takes its thinking as a level (Strata's `--reasoning-effort`: `none` to
 * `xhigh`, the default of a request that names none) and not as a mode with a budget of tokens
 * (llama.cpp's). The knob says so in the fields it writes.
 */
export function thinkingIsLevel(preview: ProfilePreview | null): boolean {
  return knobNamed(preview, KNOB.reasoningMode)?.fields.includes('effort') ?? false;
}

/** The value the launch runs with, `null` when nothing states it. */
export function valueOf(preview: ProfilePreview | null, name: string): string | null {
  return knobNamed(preview, name)?.value ?? null;
}
