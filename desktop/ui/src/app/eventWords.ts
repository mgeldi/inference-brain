// The window's own words for the kinds of the daemon's event log, and the icon that goes with them.
// One table for the events card of Activity and the "Recent" card of the start page, so that the same
// event reads the same on both. A kind the window lists has words in English and German and one icon
// of its own; a kind it lists as `LOGS_ONLY` is a diagnostic of the machinery (a readiness marker,
// the scope a process was placed in, the per-request bookkeeping of the port, what a sidecar, a crash
// bundle or a ledger file did) and is never listed as an event: it stays in the logs, and reaches the
// window only when the daemon itself says it is a warning or an error, in the daemon's own sentence.
// A kind of a newer daemon, which this build has no words for, is shown in the daemon's sentence, so
// that nothing important is hidden. The full list of the daemon's kinds lives with the test that
// proves this table covers it (`screens/activity/__tests__/kinds.ts`).
//
// The icons follow the meaning, not the state of a model: a start is the green check, a fact that
// needs no action is the info mark, a warning is the triangle, a failure is the error mark, and the
// moon stands only for sleeping and waking. Nothing that has finished spins: a row of this list is
// history.
import type { GlyphName } from '../components/state/glyphs';
import type { I18n, MessageKey } from '../i18n';

/** The icon of an event row: a drawn state glyph, the info mark, the warning triangle, the error mark. */
export type EventIcon = GlyphName | 'info' | 'warn' | 'error';

export interface EventWords {
  /** The icon that carries the meaning of the kind. */
  readonly icon: EventIcon;
  /** The row's words. `{model}` is filled with the model the event names. */
  readonly title: MessageKey;
  /** The words name the event's model. */
  readonly model?: boolean;
  /** The words say it all: the daemon's sentence is for the logs, not for the row. */
  readonly quiet?: boolean;
  /** The word for the duration the event carries, when the row shows one. */
  readonly duration?: DurationKey;
}

/** The words that take a `{time}` and nothing else, so the caller fills one value for every kind. */
export type DurationKey =
  | 'home.recent.loadedIn'
  | 'activity.events.kinds.memorySavedIn'
  | 'activity.events.kinds.memoryRestoredIn';

/**
 * The diagnostics of the machinery: the logs keep them, the window does not list them as events. None
 * of them is something a person did or can act on — the life of the service's own bookkeeping, of the
 * sidecar, of files and ledgers, of a socket's per-request counting. A kind of this list that the
 * daemon reports as a warning or an error is shown, in the daemon's words: a problem is never hidden.
 */
export const LOGS_ONLY: readonly string[] = [
  // The readiness of a launch as the engine's own marker, and the scope its process was placed in:
  // an operator's facts. The owner read all of these as events.
  'startup_marker',
  'backend_scoped',
  'backend_scope_unavailable',
  'oom_score_adj_failed',
  // The conversation memory's bookkeeping: what a build does with it, what a release does not carry.
  'prompt_cache_writeback_unavailable',
  'prompt_cache_staged',
  'prompt_cache_unavailable',
  'prompt_cache_release_unconfirmed',
  'prompt_cache_release_reconfirmed',
  'context_probe_started',
  'context_probe_restored',
  'conversation_prepared',
  'conversation_legacy_import',
  // An earlier build's preferences file moved to where it lives now: bookkeeping of the service's files.
  'hibernation_policy_moved',
  // The service's own steps of its life: the window says what the service is, not every step of it.
  'initialized',
  'shutdown_requested',
  'shutdown',
  'shutdown_stop_failed',
  'backend_shutdown',
  'lifecycle_worker_panic',
  // The approval sidecar's process life: what it means for a person is told by the model's own rows.
  'approval_started',
  'approval_restarted',
  'approval_stopped',
  'approval_stop_failed',
  'approval_start_failed',
  'approval_exited_unexpected',
  // The card's memory byte by byte: the lease is the event, the waiting for the memory is the machinery.
  // A memory that could not be read or did not come back is a warning, with words of its own below.
  'gpu_memory_released',
  'lease_resume_cancelled',
  'pre_start_hook',
  'fallback_recovery_backoff',
  // The public port's counting of requests and its socket errors.
  'gateway_client_disconnected',
  'gateway_request_routed',
  'gateway_slots_admitted',
  'gateway_accept_error',
  'gateway_connection_refused',
  'gateway_body_budget_full',
  'gateway_listener_respawned',
  // Files: crash bundles, history, the energy ledger, the remembered last model.
  'model_history_unavailable',
  'model_telemetry_unavailable',
  'crash_log_written',
  'crash_log_write_failed',
  'crash_bundle_staging_swept',
  'crash_bundle_sweep_failed',
  'last_model_write_failed',
  'last_model_remove_failed',
  'energy_clock_ahead',
  'energy_history_damaged',
  'energy_file_ahead',
];

const WORDS: Readonly<Record<string, EventWords>> = {
  // ---- a model starting, switching, falling back
  started: { icon: 'ready', title: 'home.recent.started', model: true, duration: 'home.recent.loadedIn' },
  default_started: { icon: 'ready', title: 'activity.events.kinds.defaultStarted' },
  last_model_started: { icon: 'ready', title: 'activity.events.kinds.lastModelStarted' },
  switched: { icon: 'ready', title: 'home.recent.started', model: true, duration: 'home.recent.loadedIn' },
  restarted: { icon: 'ready', title: 'activity.events.kinds.restarted' },
  mode_changed: { icon: 'info', title: 'activity.events.kinds.modeChanged' },
  recovered: { icon: 'ready', title: 'activity.events.kinds.recovered' },
  fallback_started: { icon: 'ready', title: 'activity.events.kinds.fallbackTaken' },
  fallback_after_failure: { icon: 'ready', title: 'activity.events.kinds.fallbackTaken' },
  fallback_started_after_unexpected_exit: { icon: 'ready', title: 'activity.events.kinds.fallbackTaken' },
  fallback_started_after_stop: { icon: 'ready', title: 'activity.events.kinds.fallbackAfterStop' },
  fallback_after_unexpected_exit_failed: { icon: 'warn', title: 'activity.events.kinds.fallbackFailed' },
  switch_failed_fallback: { icon: 'warn', title: 'activity.events.kinds.switchFailed' },
  model_start_refused: { icon: 'warn', title: 'activity.events.kinds.startRefused', model: true },
  preflight_warning: { icon: 'warn', title: 'home.recent.memoryCheck' },
  draft_layers_unavailable: { icon: 'warn', title: 'activity.events.kinds.draftLayersUnavailable', model: true },
  pre_start_hook_failed: { icon: 'warn', title: 'activity.events.kinds.hookNoAnswer' },
  hibernation_wake: { icon: 'sleeping', title: 'activity.events.kinds.woke' },
  // ---- the engine becoming ready
  backend_ready: { icon: 'ready', title: 'activity.events.kinds.engineAnswers' },
  // The daemon's sentence of an engine that stopped answering is an operator's (its health route, its
  // fields): the row says it in the window's language, and "Why?" and the logs keep the sentence.
  backend_unavailable: { icon: 'warn', title: 'activity.events.kinds.engineNoAnswer', quiet: true },
  readiness_timeout: { icon: 'warn', title: 'activity.events.kinds.engineSlow' },
  // ---- the card's memory around a stop: a reading that failed, or memory that did not come back
  gpu_memory_release_unknown: { icon: 'warn', title: 'home.recent.memoryUnread', quiet: true },
  gpu_memory_release_timeout: { icon: 'warn', title: 'home.recent.memoryNotBack', quiet: true },
  // ---- the life of a model
  model_started: { icon: 'ready', title: 'home.recent.started', model: true, duration: 'home.recent.loadedIn' },
  model_stopped: { icon: 'stopped', title: 'home.recent.stopped', model: true },
  model_unloaded: { icon: 'stopped', title: 'home.recent.stopped', model: true },
  model_hibernated: { icon: 'sleeping', title: 'home.recent.slept', model: true },
  model_exited_unexpected: { icon: 'failed', title: 'home.recent.exited', model: true },
  model_stayed_stopped_after_unexpected_exit: { icon: 'stopped', title: 'home.recent.stayedStopped', model: true },
  daemon_started_idle: { icon: 'info', title: 'home.recent.serviceStarted' },
  hibernation_blocked: { icon: 'sleeping', title: 'activity.events.kinds.sleepBlocked' },
  // ---- the card lent out
  gpu_lease_acquired: { icon: 'lent', title: 'home.recent.leaseOn' },
  gpu_lease_released: { icon: 'lent', title: 'home.recent.leaseOff' },
  gpu_lease_revoked: { icon: 'lent', title: 'home.recent.leaseOff' },
  lease_holder_gone: { icon: 'lent', title: 'home.recent.leaseGone' },
  lease_resumed: { icon: 'ready', title: 'activity.events.kinds.tookCardBack', duration: 'home.recent.loadedIn' },
  lease_resume_failed: { icon: 'warn', title: 'activity.events.kinds.takeBackFailed' },
  lease_resume_gave_up: { icon: 'warn', title: 'activity.events.kinds.takeBackGaveUp' },
  // ---- the conversation and its memory
  prompt_cache_saved: { icon: 'info', title: 'home.recent.memorySaved', duration: 'activity.events.kinds.memorySavedIn' },
  prompt_cache_restored: { icon: 'info', title: 'home.recent.memoryRestored', duration: 'activity.events.kinds.memoryRestoredIn' },
  conversation_captured: { icon: 'info', title: 'activity.events.kinds.conversationSaved' },
  conversation_capture_unrecorded: { icon: 'warn', title: 'activity.events.kinds.conversationNotSaved' },
  // ---- the PC's power, and the public port
  host_performance_lost: { icon: 'warn', title: 'home.recent.performanceMissing', quiet: true },
  host_performance_restored: { icon: 'ready', title: 'home.recent.performanceBack', quiet: true },
  gateway_switched: { icon: 'ready', title: 'activity.events.kinds.portSwitched' },
  gateway_switch_failed: { icon: 'warn', title: 'activity.events.kinds.portSwitchFailed' },
  gateway_auth_rejected: { icon: 'warn', title: 'home.recent.appRefused', quiet: true },
  gateway_host_forbidden: { icon: 'warn', title: 'home.recent.requestRefused', quiet: true },
  gateway_image_refused: { icon: 'warn', title: 'activity.events.kinds.imageRefused', model: true },
  gateway_loading_paused: { icon: 'info', title: 'activity.events.kinds.refusedByPause' },
  gateway_token_unavailable: { icon: 'warn', title: 'home.recent.keysUnreadable', quiet: true },
  gateway_token_keyring: { icon: 'error', title: 'activity.events.kinds.keyNotStored' },
};

/** The window's words for a kind, or `undefined` for a logs-only kind and for a kind this build has no words for. */
export function wordsOf(kind: string, severity?: string): EventWords | undefined {
  if (kind === 'gateway_token_keyring' && severity === 'info') {
    return { icon: 'ready', title: 'activity.events.kinds.keyStored' };
  }
  // A save of the switch cache that failed is a warning: the memory was not kept, and the row says so.
  if (kind === 'prompt_cache_saved' && (severity === 'warn' || severity === 'error')) {
    return { icon: 'warn', title: 'activity.events.kinds.conversationNotSaved' };
  }
  return LOGS_ONLY.includes(kind) ? undefined : WORDS[kind];
}

/** Whether the daemon's bookkeeping of this kind stays in the logs: an event a person is not meant to read. */
export function isLogsOnly(kind: string): boolean {
  return LOGS_ONLY.includes(kind);
}

/**
 * Whether an event of this kind is listed for a person. The diagnostics of the machinery are not,
 * unless the daemon reports them as a warning or an error: a problem is never hidden.
 */
export function listedForPerson(kind: string, severity: string): boolean {
  if (wordsOf(kind) !== undefined) return true;
  return isLogsOnly(kind) ? severity === 'warn' || severity === 'error' : true;
}

/** The row's words: `{model}` filled with the model the event names. */
export function titleOf(words: EventWords, i18n: I18n, model: string): string {
  return words.model === true ? i18n.dynamic(words.title, { model }) : i18n.dynamic(words.title);
}
