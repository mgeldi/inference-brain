// What the model page does to what it has staged: the slider and the choices, the Expert view's
// edits, the exact memory size, the two names. Each is a function of the page that is the same one
// for its whole life and reads the latest state when it is called (`stable.ts`), so a section that is
// handed one is not drawn again because a step of the memory slider made a new closure.
import type { KnobEdit } from '../../api/preview';
import type { ThinkingId, PresetId } from './choices';
import { checkExact } from './exact';
import { PRESET_FIELDS, THINKING_FIELDS, withExpertEdits, withoutFields } from './expert/profile';
import { sameArgs } from './expert/raw';
import { useStable } from './stable';
import type { Staged } from './staging';

/** What the setters stage through, and the figures they judge a change by. */
export interface SetterInput {
  /** Stages `next`, and what was being typed as the exact memory size is done with when it carries a memory. */
  readonly change: (next: Partial<Staged>) => void;
  /** Stages what `next` makes of the staged state. */
  readonly patch: (next: (before: Staged) => Partial<Staged>) => void;
  /** Takes the apply's phase away (a refusal said under the bar), as every change does. */
  readonly clear: () => void;
  /** Takes everything staged back. */
  readonly discard: () => void;
  /** The stops of the memory slider. */
  readonly stops: readonly number[];
  /** What the launch does with images now: the switch put back is no change. */
  readonly readsImages: boolean;
  /** The raw arguments the catalog row has: the field put back is no change. */
  readonly savedArgs: readonly string[];
  /** The most tokens per slot the exact size takes. */
  readonly ceiling: number;
  readonly placeRest: boolean;
  /** The memory that fits, when the verdict says the staged one does not. */
  readonly memoryFix: number | null;
}

export interface StagedSetters {
  readonly setContextIndex: (index: number) => void;
  readonly setPreset: (id: PresetId) => void;
  readonly clearPreset: () => void;
  readonly setVision: (on: boolean) => void;
  readonly setThinking: (id: ThinkingId) => void;
  readonly setExpert: (edits: readonly KnobEdit[]) => void;
  readonly unsetExpert: (fields: readonly string[]) => void;
  readonly setArgs: (args: readonly string[]) => void;
  readonly stageContext: (tokens: number) => void;
  readonly typeContext: (text: string) => void;
  readonly settleContext: () => void;
  readonly setName: (text: string) => void;
  readonly setAlias: (text: string) => void;
  readonly toggleRest: () => void;
  readonly fixMemory: () => void;
  readonly discard: () => void;
}

export function useStagedSetters({ change, patch, clear, discard, stops, readsImages, savedArgs, ceiling, placeRest, memoryFix }: SetterInput): StagedSetters {
  return {
    setContextIndex: useStable((index: number) => {
      const tokens = stops[index];
      if (tokens !== undefined) change({ context: tokens });
    }),
    setPreset: useStable((id: PresetId) => {
      patch((before) => ({ preset: id, clearPreset: false, expert: withoutFields(before.expert, PRESET_FIELDS) }));
    }),
    clearPreset: useStable(() => {
      patch((before) => ({ preset: null, clearPreset: true, expert: withoutFields(before.expert, PRESET_FIELDS) }));
    }),
    // Only a change from what the launch does is staged: the switch put back is no change.
    setVision: useStable((on: boolean) => {
      change({ vision: on === readsImages ? null : on });
    }),
    setThinking: useStable((id: ThinkingId) => {
      patch((before) => ({ thinking: id, expert: withoutFields(before.expert, THINKING_FIELDS) }));
    }),
    setExpert: useStable((edits: readonly KnobEdit[]) => {
      patch((before) => ({ expert: withExpertEdits(before.expert, edits) }));
    }),
    unsetExpert: useStable((fields: readonly string[]) => {
      patch((before) => ({ expert: withoutFields(before.expert, fields) }));
    }),
    setArgs: useStable((args: readonly string[]) => {
      patch(() => ({ args: sameArgs(args, savedArgs) ? null : args }));
    }),
    stageContext: useStable((tokens: number) => {
      change({ context: tokens });
    }),
    typeContext: useStable((text: string) => {
      patch(() => ({ contextText: text }));
    }),
    settleContext: useStable(() => {
      patch((before) => {
        const check = before.contextText === null ? null : checkExact(before.contextText, ceiling);
        return check?.kind === 'ok' ? { context: check.tokens, contextText: null } : {};
      });
    }),
    setName: useStable((text: string) => {
      patch(() => ({ nameText: text }));
    }),
    setAlias: useStable((text: string) => {
      patch(() => ({ aliasText: text }));
    }),
    toggleRest: useStable(() => {
      change({ placeRest: !placeRest });
    }),
    fixMemory: useStable(() => {
      if (memoryFix !== null) change({ context: memoryFix });
    }),
    discard: useStable(() => {
      clear();
      discard();
    }),
  };
}
