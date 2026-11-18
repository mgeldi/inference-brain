// The seven steps of the setup and where a window that opens in the middle of it starts. There is no
// stored cursor (SET-009): what is finished is read from what the daemon and the product service
// say now, so a setup that was left (closed, crashed, put off) resumes at the first thing that is
// not done, and a machine that is already set up has nothing to resume. Pure: no React, no words.
import type { Dashboard, ProductSnapshot } from '../../api';
import { liveStateOf, type LiveKind } from '../../app/liveState';
import type { Connection } from '../../app/store';
import { hasIncompatibleGpu } from '../engines/model';
import { hasTopPair } from './pairs';
import { setupFactOf, type SetupFact } from './setupJob';

export const STEPS = ['check', 'recommend', 'engine', 'model', 'memory', 'load', 'done'] as const;
export type StepId = (typeof STEPS)[number];

/** The steps the recommended way skips: they are only visited with "Choose manually". */
export const OPTIONAL_STEPS: readonly StepId[] = ['engine', 'model', 'memory'];

/** What is already true, as the snapshots say it. */
export interface Facts {
  /** An engine is registered in a catalog that is there, so a model has something to run on. */
  readonly engine: boolean;
  /** A model of the catalog is on this PC. */
  readonly model: boolean;
  /** The library has a pair to recommend for this PC, for either purpose (`pairs` of the product snapshot). */
  readonly pairs: boolean;
  /** The one-button setup: a chain runs (`active`) or the last one failed (`failed`), as the product's jobs say. */
  readonly setupJob: SetupFact;
  /** What the app is doing with a model right now. */
  readonly live: LiveKind;
}

export function factsOf(input: {
  readonly product: ProductSnapshot;
  readonly dashboard: Dashboard | null;
  readonly connection: Connection;
}): Facts {
  const { product, dashboard, connection } = input;
  return {
    // A runtime recorded in the product's state file does not make an engine of a catalog that is
    // not there (it was deleted, or made somewhere else): the engine step writes it again.
    engine: product.catalog_state.state === 'present' && product.runtimes.some((runtime) => !hasIncompatibleGpu(product, runtime.backend)),
    model: product.catalog.models.some((model) => model.available),
    pairs: hasTopPair(product),
    setupJob: setupFactOf(product.jobs),
    live: liveStateOf({ connection, dashboard, product }).kind,
  };
}

/** The kinds of live state in which a model is up and answering (or only asleep or lent). */
const SERVING: readonly LiveKind[] = ['ready', 'sleeping', 'lent'];
/** The kinds in which a start is under way or has just failed: the loading step says which. */
const STARTING: readonly LiveKind[] = ['loading', 'restoring', 'failed'];
/** The kinds in which a start is under way. */
const UNDER_WAY: readonly LiveKind[] = ['loading', 'restoring'];

/**
 * The first step that is not done. Only a setup job is a setup: a model that loads beside none (a
 * client switched the endpoint to it) is the app at work, and the window opens at the end, which
 * says what runs, never at "Wird eingerichtet · Schritt 6 von 7" for a setup nobody started.
 */
export function resumeStep(facts: Facts): StepId {
  if (facts.model) {
    if (SERVING.includes(facts.live)) return 'done';
    if (STARTING.includes(facts.live) && facts.setupJob !== null) return 'load';
    if (UNDER_WAY.includes(facts.live)) return 'done';
    return 'memory';
  }
  // A setup that runs, or stopped at a part, is finished or retried where its progress is shown. It is asked
  // before the engine: on a first run the chain is installing the engine, which is not there yet.
  if (facts.setupJob !== null) return 'recommend';
  // The window opens on the recommendation when there is one: the PC check is one line above it.
  if (facts.pairs) return 'recommend';
  return facts.engine ? 'model' : 'check';
}

export function indexOfStep(step: StepId): number {
  return STEPS.indexOf(step);
}

/** The step after `step`, or `null` after the last. */
export function stepAfter(step: StepId): StepId | null {
  return STEPS[indexOfStep(step) + 1] ?? null;
}

/** The step before `step`, or `null` before the first. */
export function stepBefore(step: StepId): StepId | null {
  return STEPS[indexOfStep(step) - 1] ?? null;
}

/**
 * The model the setup is about when the person has not chosen one in this window (a window that
 * opens in the middle of it): the one the app is working with, else the first on this PC.
 */
export function fallbackModel(input: {
  readonly product: ProductSnapshot;
  readonly dashboard: Dashboard | null;
  readonly connection: Connection;
}): string | null {
  const live = liveStateOf(input);
  return live.model?.key ?? input.product.catalog.models.find((model) => model.available)?.key ?? null;
}
