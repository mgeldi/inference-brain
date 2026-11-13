// What the wizard hands to each of its steps: where to go, the model the person chose, and what the
// scan and the start have said. One object, so a step takes two props and no more.
import type { JobId } from '../../api';
import type { SetupMemory } from './setupJob';
import type { StepId } from './steps';
import type { Scan, Starter } from './useWizardData';

/** What the wizard remembers of the one-button setups of this window, across its steps (`setupJob.ts`). */
export interface SetupLedger extends SetupMemory {
  /** The setup this window started: its end is shown to the person who started it. */
  readonly track: (id: JobId) => void;
  /** The end of a setup has been dealt with: the step shows the choice again. */
  readonly dismiss: (id: JobId) => void;
}

export interface Nav {
  readonly go: (step: StepId) => void;
  readonly back: () => void;
  readonly next: () => void;
  /** The catalog key of the model the setup is about, or `null` before one is chosen or found. */
  readonly modelKey: string | null;
  readonly chooseModel: (key: string) => void;
  /** The engine of the pair the person chose to leave ("Choose manually"), or `null`: the engine step starts on it. */
  readonly engineHint: string | null;
  readonly hintEngine: (backend: string | null) => void;
  /** The engine the person went on with from the engine step, or `null`: the model step shows its pairs first. */
  readonly engine: string | null;
  readonly chooseEngine: (backend: string) => void;
  /** Opens the recommendation with this pair chosen, so that its one button sets it up. */
  readonly choosePair: (id: string) => void;
  readonly scan: Scan;
  readonly starter: Starter;
  readonly setup: SetupLedger;
  /** The pair another screen sent the person here to set up ("Suitable for this PC"): the step it opens on chooses it. */
  readonly pairHint?: string | null;
}

/**
 * What another screen hands the wizard in the location's state: open on the recommendation, with this
 * pair chosen, or with the library's own first choice (`pair: null`, "Recommended for this PC").
 */
export interface WizardAsk {
  readonly step: 'recommend';
  readonly pair: string | null;
}

/** The ask that opens the recommendation as it is, with no pair chosen by another screen. */
export const RECOMMENDATION_ASK: WizardAsk = { step: 'recommend', pair: null };

/** The ask of a location's state, when it is one. */
export function wizardAskOf(state: unknown): WizardAsk | null {
  if (typeof state !== 'object' || state === null) return null;
  const { step, pair } = state as { readonly step?: unknown; readonly pair?: unknown };
  if (step !== 'recommend') return null;
  if (pair === null || pair === undefined) return RECOMMENDATION_ASK;
  return typeof pair === 'string' && pair !== '' ? { step, pair } : null;
}
