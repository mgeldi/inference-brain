// The Settings actions of the fixture that touch the daemon (T-09H): the hibernation policy the
// window writes with `set_hibernation`, and the restart the shell does for "Restart now" after a new
// gateway key. Fixture-only (nothing here is in the production bundle). The policy edit is checked
// the way the library and the daemon check it (`HibernationEdit::apply`, `HibernationPolicy::validate`),
// with their words, and lands in the dashboard the page reads; the restart takes the connection away
// for a moment, as the shell's restart does, and ends with the job's result `{ restarted: true }`.
import type { ConnectionState, Dashboard, HibernationEdit, JobId, JobSnapshot, ProductAction } from './types';

/** How long the fixture daemon is away while the shell restarts it. */
export const RESTART_MS = 1200;

/** The words of the daemon's own refusals (`PolicyError`, `ProductError::HibernationPolicy`). */
export const POLICY_WORDS = {
  idleMinutes: 'Idle minutes must be a positive number that fits a duration',
  contexts: 'Saved conversations must be at least one',
  cacheSize: 'Cache size must be greater than zero',
  empty: 'the edit names no field of the hibernation policy',
  noDaemon: 'no supervisor is answering on the configured local socket',
} as const;

type Policy = NonNullable<Dashboard['status']['hibernation']['policy']>;

export type PolicyEdit = { readonly policy: Policy; readonly error: null } | { readonly policy: null; readonly error: string };

/** `policy` with the fields of `edit` put in, or the daemon's words for why that is not a policy. */
export function editPolicy(policy: Policy, edit: HibernationEdit): PolicyEdit {
  const named = [edit.enabled, edit.idle_minutes, edit.max_contexts, edit.max_cache_bytes].some((field) => field !== undefined);
  if (!named) return { policy: null, error: POLICY_WORDS.empty };
  const next: Policy = {
    ...policy,
    enabled: edit.enabled ?? policy.enabled,
    idle_minutes: edit.idle_minutes ?? policy.idle_minutes,
    max_contexts: edit.max_contexts ?? policy.max_contexts,
    max_cache_bytes: edit.max_cache_bytes ?? policy.max_cache_bytes,
  };
  if (!Number.isInteger(next.idle_minutes) || next.idle_minutes < 1) return { policy: null, error: POLICY_WORDS.idleMinutes };
  if (!Number.isInteger(next.max_contexts) || next.max_contexts < 1) return { policy: null, error: POLICY_WORDS.contexts };
  if (!(next.max_cache_bytes > 0)) return { policy: null, error: POLICY_WORDS.cacheSize };
  return { policy: next, error: null };
}

/** What these actions read and change of the fixture. */
export interface SettingsHost {
  /** The dashboard the page reads, or `null` when no daemon answers. */
  dashboard(): Dashboard | null;
  /** Shows a dashboard (the policy the daemon runs under after a write). */
  show(dashboard: Dashboard): void;
  /** Tells the page where the connection stands. */
  connect(state: ConnectionState): void;
  /** The scripted refusal's words (`refuseNext`), once; a scripted rejection throws. */
  refusal(): string | null;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
  later(milliseconds: number, work: () => void): void;
}

function failed(host: SettingsHost, label: string, words: string): JobId {
  return host.newJob(label, 'failed', { error: words }).id;
}

function setHibernation(host: SettingsHost, edit: HibernationEdit): JobId {
  const label = 'set_hibernation';
  const refused = host.refusal();
  if (refused !== null) return failed(host, label, refused);
  const dashboard = host.dashboard();
  const policy = dashboard?.status.hibernation.policy ?? null;
  if (dashboard === null || policy === null) return failed(host, label, POLICY_WORDS.noDaemon);
  const edited = editPolicy(policy, edit);
  if (edited.error !== null) return failed(host, label, edited.error);
  host.show({ ...dashboard, status: { ...dashboard.status, hibernation: { ...dashboard.status.hibernation, policy: edited.policy } } });
  return host.newJob(label, 'succeeded', { result: { policy: edited.policy } }).id;
}

/** The shell blocks until the daemon is back: the connection goes away, then returns, then the job ends. */
function restartDaemon(host: SettingsHost): Promise<JobId> {
  const label = 'restart_daemon';
  const refused = host.refusal();
  if (refused !== null) return Promise.resolve(failed(host, label, refused));
  host.connect('gone');
  return new Promise<JobId>((resolve) => {
    host.later(RESTART_MS, () => {
      host.connect('connected');
      resolve(host.newJob(label, 'succeeded', { result: { restarted: true } }).id);
    });
  });
}

/** The job of `action` when it is one of these, else `null` (and nothing is touched). */
export function playSettingsAction(host: SettingsHost, action: ProductAction): Promise<JobId> | null {
  if (action.action !== 'control') return null;
  const { command } = action;
  if (command.action === 'restart_daemon') return restartDaemon(host);
  // The edit is the command itself: its fields beside the tag, the tag ignored.
  if (command.action === 'set_hibernation') return Promise.resolve(setHibernation(host, command));
  return null;
}
