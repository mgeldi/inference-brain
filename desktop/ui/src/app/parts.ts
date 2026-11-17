// What `useDashboard` and `useLive` hand a component, worked out without React so that a test can
// run it over a sequence of states: the same object back while nothing the component reads changed.
// The store already keeps a part of the dashboard that did not change as the same object
// (`lib/share.ts`), so "did it change" is one `===` per part.
import type { Dashboard, ProductSnapshot } from '../api';
import { shared } from '../lib/share';
import { liveStateOf, type LiveDashboard, type LiveState } from './liveState';
import type { AppState, Connection } from './store';

/** The parts of the dashboard `useDashboard` hands out: only the ones that were named. */
export type DashboardParts<K extends keyof Dashboard> = Pick<Dashboard, K>;

function pick<K extends keyof Dashboard>(dashboard: Dashboard, parts: readonly K[]): DashboardParts<K> {
  return Object.fromEntries(parts.map((part) => [part, dashboard[part]])) as DashboardParts<K>;
}

/**
 * `held` while each part of `parts` is still the object `held` has for it, else the dashboard
 * reduced to those parts; `null` before the first dashboard.
 */
export function partsOf<K extends keyof Dashboard>(
  held: DashboardParts<K> | null,
  dashboard: Dashboard | null,
  parts: readonly K[],
): DashboardParts<K> | null {
  if (dashboard === null) return null;
  if (held !== null && parts.every((part) => held[part] === dashboard[part])) return held;
  return pick(dashboard, parts);
}

/** What `useLive` reads besides the connection, the dashboard and the product. */
export interface LiveOptions {
  /** The person stopped the daemon from this window (the store's `daemonStopped`): its absence reads "stopped", not "not answering". */
  readonly stoppedByUser?: boolean;
  /** A late answer is still the last known state: only a daemon that is gone has none to show. */
  readonly lateIsKnown?: boolean;
}

/** The inputs `liveStateOf` was last run on, and what it said. */
export interface LiveHeld {
  readonly connection: Connection;
  readonly dashboard: LiveDashboard | null;
  readonly product: ProductSnapshot | null;
  readonly stopped: boolean;
  readonly live: LiveState;
}

/**
 * The state of the app (`liveStateOf`) for `state`: `held` itself while its inputs are the same
 * objects, else the new result, shared with the last one so that a result that says the same is the
 * same object (a tick that moves the GPU's figures but not what the state tells).
 */
export function liveOf(held: LiveHeld | null, state: AppState, options: LiveOptions): LiveHeld {
  const { connection: heard, dashboard, product, daemonStopped } = state;
  const connection = options.lateIsKnown === true && heard === 'lost' ? 'connected' : heard;
  const stopped = options.stoppedByUser === true && daemonStopped;
  if (held?.connection === connection && held.dashboard === dashboard && held.product === product && held.stopped === stopped) return held;
  const live = shared(held?.live ?? null, liveStateOf({ connection, dashboard, product, stoppedByUser: stopped }));
  return { connection, dashboard, product, stopped, live };
}

/** What `useSharedState` last worked out: the state and the selector it was worked out for, and the value. */
export interface SelectionHeld<T> {
  readonly seen: AppState;
  readonly select: (state: AppState) => T;
  readonly value: T;
}

/**
 * The value `select` works out of `state`, as the object `held` has for it while it says the same
 * (`lib/share.ts`): `held` itself while both the state and the selector are the ones it was worked
 * out for. The selector is compared as well as the state, because a selector that closes over a prop
 * answers differently when the prop changes and the store does not.
 */
export function selectionOf<T>(held: SelectionHeld<T> | null, state: AppState, select: (state: AppState) => T): SelectionHeld<T> {
  if (held !== null && held.seen === state && held.select === select) return held;
  return { seen: state, select, value: shared(held?.value, select(state)) };
}
