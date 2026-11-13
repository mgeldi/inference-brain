// What "Sleep when idle" does for the model that runs now, in the daemon's own terms: whether it
// sleeps by a plain unload (its launch cannot keep its conversation), stays loaded by the policy, or
// is held off for a reason the daemon names. Nothing is said while the switch is off, while no
// model is loaded, or when the model sleeps with its conversation kept (WIN-218).
import type { Status } from '../../api';

type Hibernation = Status['hibernation'];

export type SleepNote =
  | { readonly kind: 'cold'; readonly model: string }
  | { readonly kind: 'kept'; readonly model: string }
  | { readonly kind: 'blocked'; readonly model: string; readonly reason: string };

/** The note of the running model, or null when there is nothing to say. */
export function sleepNote(hibernation: Hibernation): SleepNote | null {
  const policy = hibernation.policy;
  const model = hibernation.remembered_model;
  if (policy === null || !policy.enabled || model === null || hibernation.state !== 'loaded') return null;
  if (hibernation.blocked_reason !== null) return { kind: 'blocked', model, reason: hibernation.blocked_reason };
  if (hibernation.restore_mode !== 'cold_reload') return null;
  return policy.unsupported_backend === 'keep_loaded' ? { kind: 'kept', model } : { kind: 'cold', model };
}
