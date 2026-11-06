// Where the wizard opens, and when it stops waiting to know. The step is read from the snapshots
// (`steps.ts`), and a window that has no dashboard cannot read the daemon's side of them. That is
// not a reason to wait: on a first run no daemon runs until the setup has made a catalog, so `gone`
// with no dashboard is a complete answer. A state that is only slow to arrive (`unknown`, or `lost`
// before any dashboard came) is waited for a bounded time, then the step is read from what is
// known: on a machine with nothing set up that is the first step. Pure: no React, no timers.
import type { Dashboard, ProductSnapshot } from '../../api';
import { setupPending } from '../../app/liveState';
import type { Connection } from '../../app/store';
import { factsOf, resumeStep, type StepId } from './steps';

/** How long the wizard waits for the state of the daemon before it opens at what the product says. */
export const START_WAIT_MS = 4000;

export interface StartInput {
  readonly product: ProductSnapshot | null;
  readonly dashboard: Dashboard | null;
  readonly connection: Connection;
}

/**
 * Whether the snapshots say enough to place the person: a setup that is pending is placed by the
 * product alone (no daemon runs for it, so none is waited for); any other is placed by the product
 * and the daemon's side of it, or its absence.
 */
export function stateKnown(input: StartInput): boolean {
  const { product, dashboard, connection } = input;
  if (product === null) return false;
  return setupPending(product) || (connection !== 'unknown' && (dashboard !== null || connection === 'gone'));
}

/**
 * The step to open at, or `null` while the wizard still waits. `waited` is true once
 * `START_WAIT_MS` has passed; the product itself is always needed, since every step draws it.
 */
export function startStepOf(input: StartInput, waited: boolean): StepId | null {
  const { product, dashboard, connection } = input;
  if (product === null) return null;
  if (!stateKnown(input) && !waited) return null;
  return resumeStep(factsOf({ product, dashboard, connection }));
}
