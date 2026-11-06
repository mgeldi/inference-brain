// The fallback model of the start page: the one the daemon switches to on "fallback" (the catalog's
// `fallback_model`, else its default model). Whether the head offers the switch, and whether it is
// one that would change anything, is worked out here from the live state; pure, so that a test can
// run it over every scenario file.
import type { Dashboard } from '../../api';
import type { LiveKind, LiveState } from '../../app/liveState';

/** What the more-actions menu knows about the switch to the fallback model. */
export interface FallbackOffer {
  /** The catalog key of the fallback model (`status.fallback_model`). */
  readonly key: string;
  /** Its shown name; the key when the model list does not hold the row. */
  readonly name: string;
  /** It is the model that runs now: the switch would change nothing, so the entry is disabled. */
  readonly active: boolean;
}

/**
 * The states in which the switch is a choice: a model that runs or is asleep, one the owner
 * stopped, one that failed (the way out the daemon itself takes). While a model loads, restores or
 * stops a switch is already in flight, and while the GPU is lent the daemon refuses one.
 */
const OFFERED: ReadonlySet<LiveKind> = new Set<LiveKind>(['ready', 'sleeping', 'stopped', 'failed']);

/** The fallback entry for `live`, or `null` when none is configured or the state does not offer it. */
export function fallbackOf(live: LiveState, dashboard: Dashboard | null): FallbackOffer | null {
  if (dashboard === null || !OFFERED.has(live.kind)) return null;
  const key = dashboard.status.fallback_model.trim();
  if (key === '') return null;
  const row = dashboard.models.models.find((candidate) => candidate.key === key);
  const name = row === undefined || row.display_name.trim() === '' ? key : row.display_name;
  return { key, name, active: live.kind === 'ready' && dashboard.status.model === key };
}
