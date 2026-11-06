// Two control actions of the fixture daemon: "fallback" (switch to the model the catalog names as its
// fallback) and "shutdown" (stop the service and every model it runs). The first plays out as a switch
// like any other; the second leaves no daemon, as the `daemon-gone` scenario has it. Fixture-only: nothing
// here is in the production bundle.
import type { Dashboard } from './types';

/** The daemon's words when the catalog names no fallback model (and no default to stand in for it). */
export const NO_FALLBACK_WORDS = 'no fallback model is configured';

/** The key `fallback` switches to: the status's `fallback_model`, or `null` when it names none. */
export function fallbackKey(dashboard: Dashboard): string | null {
  const key = dashboard.status.fallback_model.trim();
  return key === '' ? null : key;
}

/** The result of a `shutdown` job: the supervisor's own answer to `POST /shutdown`. */
export const SHUTDOWN_RESULT = { stopped: true } as const;
