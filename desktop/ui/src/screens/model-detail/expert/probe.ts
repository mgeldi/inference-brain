// The context probe card as a state machine over what the daemon reports: nothing known, an
// estimate being worked out or a probe that runs (and where it is), a probe that ended well (with a
// recommendation) or that did not. The state is the daemon's, read from the dashboard; the page
// keeps nothing of its own except that it has just asked. Pure.
import {
  runEnd,
  type ActiveProbe,
  type ProbeCase,
  type ProbeEstimate,
  type ProbeRun,
  type ProbeState,
  type RunEnd,
} from '../../../api/contextProbe';

export type ProbeView =
  /** No probe of this model is known. */
  | { readonly kind: 'idle' }
  /** A probe of this model is queued or re-estimating before it stops the model. */
  | { readonly kind: 'estimating'; readonly active: ActiveProbe }
  | { readonly kind: 'running'; readonly active: ActiveProbe }
  /** A cancel was asked for; the worker has not stopped yet. */
  | { readonly kind: 'cancelling'; readonly active: ActiveProbe }
  /** The last run of this model completed; `recommended` is the total in tokens it found. */
  | { readonly kind: 'done'; readonly result: ProbeRun; readonly recommended: number | null }
  /** The last run of this model was cancelled or failed. */
  | { readonly kind: 'failed'; readonly result: ProbeRun; readonly end: Exclude<RunEnd, { kind: 'completed' }> }
  /** A probe of another model occupies the daemon: this model's can neither start nor estimate. */
  | { readonly kind: 'elsewhere'; readonly model: string };

/** The view of `modelKey` over the daemon's probe state. A probe that runs comes before a result. */
export function probeView(state: ProbeState, modelKey: string): ProbeView {
  const { active, result } = state;
  if (active !== null) {
    if (active.model !== modelKey) return { kind: 'elsewhere', model: active.model };
    if (active.status === 'running') return { kind: 'running', active };
    if (active.status === 'cancelling') return { kind: 'cancelling', active };
    return { kind: 'estimating', active };
  }
  if (result?.model !== modelKey) return { kind: 'idle' };
  const end = runEnd(result.status);
  if (end.kind === 'completed') return { kind: 'done', result, recommended: result.can_apply ? result.recommended_context : null };
  return { kind: 'failed', result, end };
}

/** The estimate that belongs to this model, or `null`. */
export function estimateOf(state: ProbeState, modelKey: string): ProbeEstimate | null {
  return state.estimate !== null && state.estimate.model === modelKey ? state.estimate : null;
}

/** Whether a probe is on its way (queued, estimating, running or being cancelled), whatever the model. */
export function busy(state: ProbeState): boolean {
  return state.active !== null;
}

// --- the facts of a result ---------------------------------------------------------------------

/** The cases that worked, and how many there were. */
export function caseCounts(result: ProbeRun): { readonly ok: number; readonly total: number } {
  return { ok: result.rows.filter((row) => row.status === 'ok').length, total: result.rows.length };
}

/** The largest context a case reached without an error: the one the engine reported, else the one asked for. */
export function highestOk(result: ProbeRun): ProbeCase | null {
  const worked = result.rows.filter((row) => row.status === 'ok');
  if (worked.length === 0) return null;
  return worked.reduce((best, row) => ((row.reported_context ?? row.requested_context) > (best.reported_context ?? best.requested_context) ? row : best));
}

export function reachedOf(row: ProbeCase): number {
  return row.reported_context ?? row.requested_context;
}

/**
 * The slider's value for a recommendation: the daemon's total over the slots the policy splits it
 * across (the rule `POST /context-probe/apply` follows), rounded down.
 */
export function perSlotOf(total: number, slots: number): number {
  return Math.max(1, Math.floor(total / Math.max(1, slots)));
}
