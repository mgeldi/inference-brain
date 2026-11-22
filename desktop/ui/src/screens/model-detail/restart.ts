// What an apply costs the running model, as the daemon reports it: how long the last start of the
// launch that runs took to be ready. A model that does not run has no restart; a launch that has
// not said how long it took says so. The window holds no figure of its own for this.
import type { Dashboard, ProductSnapshot } from '../../api';
import { DEFAULTS, flag, KEYS } from '../settings/model';

export type Restart =
  /** The model is not the one that runs: the settings apply at its next start. */
  | { readonly kind: 'next-start' }
  /** It runs, and its last start took `ms` to be ready. */
  | { readonly kind: 'known'; readonly ms: number }
  /** It runs, and the daemon has not said how long a start takes. */
  | { readonly kind: 'unknown' };

/** Whether `key` is the model the daemon runs (loading or ready; it is not a stopped or crashed one). */
export function isRunning(dashboard: Pick<Dashboard, 'status'> | null, key: string): boolean {
  if (dashboard?.status.model !== key || dashboard.status.state !== 'running') return false;
  const transition = dashboard.status.transition;
  return transition?.state !== 'running' || transition.requested_model === key;
}

export function restartOf(dashboard: Pick<Dashboard, 'status'> | null, key: string): Restart {
  if (dashboard === null || !isRunning(dashboard, key)) return { kind: 'next-start' };
  const ms = dashboard.status.startup?.ready_ms ?? null;
  return ms === null || ms <= 0 ? { kind: 'unknown' } : { kind: 'known', ms };
}

/** Whether the conversation is saved around a restart: the catalog's `prompt_cache` (on unless it says false). */
export function savesConversation(product: ProductSnapshot | null): boolean {
  return flag(product?.catalog.settings ?? {}, KEYS.promptCache) ?? DEFAULTS.promptCache;
}
