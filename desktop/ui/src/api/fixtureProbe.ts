// The context probe of the fixture: the state `GET /context-probe` reports (the probe that runs, the
// last estimate, the last result) and the three actions that move it, played on timers the way
// the daemon runs them. FIXTURE-ONLY: nothing here is in the production bundle. The figures are the
// fixture's own and come from no measurement; the shapes are `protocol::context_probe`.
//
// `?probe=` sets where the page starts: `none` (the scenario's own), `done` (a finished run with a
// recommendation, for the running model), `failed` (a run that ended in an error), `running` (a probe
// that is already on its way).
import type { ControlAction, JobId, JobSnapshot, ProductAction } from './types';

export const PROBE_STARTS = ['none', 'done', 'failed', 'running'] as const;
export type ProbeStart = (typeof PROBE_STARTS)[number];

export function probeStart(search: string): ProbeStart {
  const asked = new URLSearchParams(search).get('probe');
  return PROBE_STARTS.find((start) => start === asked) ?? 'none';
}

/** A case of a run: the memory asked for and how it went. */
interface CaseJson {
  readonly requested_context: number;
  readonly reported_context: number | null;
  readonly status: string;
  readonly ready_model_mib: number | null;
  readonly after_model_mib: number | null;
  readonly decode_tps: number | null;
  readonly draft_acceptance: string | null;
  readonly log: string;
}

export interface ProbeJson {
  active: Readonly<Record<string, unknown>> | null;
  last_estimate: Readonly<Record<string, unknown>> | null;
  last_result: Readonly<Record<string, unknown>> | null;
  output_root: string;
}

/** Contexts a run tries, in tokens, and the one past which the fixture's card runs out. */
const LADDER = [65_536, 131_072, 196_608, 229_376, 262_144];
const LAST_WORKING = 229_376;
const RECOMMENDED = 217_088;
const STEP_MS = 650;

function caseOf(requested: number, speed: number): CaseJson {
  const works = requested <= LAST_WORKING;
  return {
    requested_context: requested,
    reported_context: works ? requested : null,
    status: works ? 'ok' : 'load_failed',
    ready_model_mib: works ? 27_800 + Math.floor(requested / 64) : null,
    after_model_mib: works ? 28_100 + Math.floor(requested / 64) : null,
    decode_tps: works ? speed : null,
    draft_acceptance: null,
    log: `~/.local/state/inference-brain/context-probes/case-${String(requested)}.log`,
  };
}

function resultOf(model: string, profile: string, status: string, cases: readonly CaseJson[]): Readonly<Record<string, unknown>> {
  const worked = cases.some((entry) => entry.status === 'ok');
  return {
    id: 1,
    model,
    preset: 'balanced',
    profile,
    status,
    output_dir: '~/.local/state/inference-brain/context-probes/context-probe-1',
    recommended_context: status === 'completed' && worked ? RECOMMENDED : null,
    can_apply: status === 'completed' && worked,
    rows: cases,
  };
}

function activeOf(model: string, profile: string, status: string, done: readonly CaseJson[], next: number | null): Readonly<Record<string, unknown>> {
  const ok = done.filter((entry) => entry.status === 'ok').length;
  return {
    id: 1,
    model,
    preset: 'balanced',
    profile,
    status,
    current_context: next,
    completed_cases: done.length,
    ok_cases: ok,
    failed_cases: done.length - ok,
    last_case_context: done.at(-1)?.requested_context ?? null,
    last_reported_context: done.at(-1)?.reported_context ?? null,
    last_case_status: done.at(-1)?.status ?? null,
    output_dir: '~/.local/state/inference-brain/context-probes/context-probe-1',
  };
}

export interface ProbeHost {
  /** The model the daemon runs, if any. */
  readonly running: () => string | null;
  /** The scripted refusal of the next mutation, spent by asking. */
  readonly refusal: () => string | null;
  readonly newJob: (label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }) => JobSnapshot;
  readonly later: (milliseconds: number, work: () => void) => void;
  /** Tells the window the dashboard has changed (the probe state is part of it). */
  readonly show: () => void;
}

/** The probe of the fixture: its state and the timers that move it. */
export class ProbeFixture {
  state: ProbeJson = { active: null, last_estimate: null, last_result: null, output_root: '~/.local/state/inference-brain/context-probes' };
  private cancelRequested = false;

  constructor(start: ProbeStart, running: string | null) {
    if (running === null) return;
    if (start === 'done') this.state.last_result = resultOf(running, 'deep', 'completed', LADDER.map((requested) => caseOf(requested, 61.4)));
    if (start === 'failed') this.state.last_result = resultOf(running, 'quick', 'failed: the model did not load again after the run', LADDER.slice(0, 2).map((requested) => caseOf(requested, 60.2)));
    if (start === 'running') this.state.active = activeOf(running, 'quick', 'running', [caseOf(LADDER[0] ?? 0, 61)], LADDER[1] ?? null);
  }

  /** The job of `action` when it is one of the three probe actions, `null` when it is not. */
  play(host: ProbeHost, action: ProductAction): JobId | null {
    if (action.action !== 'control' || action.command.action !== 'context_probe') return null;
    const command = action.command;
    const refusal = host.refusal();
    if (refusal !== null) return host.newJob(command.op, 'failed', { error: refusal }).id;
    switch (command.op) {
      case 'estimate':
        return this.estimate(host, command.model, command.preset);
      case 'start':
        return this.start(host, command.model, command.depth);
      case 'cancel':
        return this.cancel(host);
    }
  }

  private estimate(host: ProbeHost, model: string, preset: string): JobId {
    if (host.running() !== model) return host.newJob('estimate', 'failed', { error: 'The estimate is for the model that is loaded now. Load this model first.' }).id;
    this.state.last_estimate = {
      model,
      preset,
      configured_context: 262_144,
      metadata_context: 262_144,
      estimated_context: RECOMMENDED,
      confidence: 'metadata',
      kv_mib_per_token: 0.0625,
      safety_margin_mib: 614,
    };
    host.show();
    return host.newJob('estimate', 'succeeded', { result: { ok: true, estimate: this.state.last_estimate } }).id;
  }

  private start(host: ProbeHost, model: string, profile: string): JobId {
    if (this.state.active !== null) return host.newJob('start', 'failed', { error: 'A context probe is already running.' }).id;
    this.cancelRequested = false;
    this.state.active = activeOf(model, profile, 'queued', [], null);
    host.show();
    const job = host.newJob('start', 'succeeded', { result: this.state.active });
    host.later(STEP_MS, () => {
      this.step(host, model, profile, []);
    });
    return job.id;
  }

  /** One case: the probe tries the next memory size, then reports it. */
  private step(host: ProbeHost, model: string, profile: string, done: readonly CaseJson[]): void {
    if (this.state.active === null) return;
    const next = LADDER[done.length];
    if (this.cancelRequested) {
      this.finish(host, model, profile, 'cancelled', done);
      return;
    }
    if (next === undefined) {
      this.finish(host, model, profile, 'completed', done);
      return;
    }
    this.state.active = activeOf(model, profile, 'running', done, next);
    host.show();
    host.later(STEP_MS, () => {
      this.step(host, model, profile, [...done, caseOf(next, 61.4)]);
    });
  }

  private finish(host: ProbeHost, model: string, profile: string, status: string, done: readonly CaseJson[]): void {
    if (this.state.active === null) return;
    this.state.last_result = resultOf(model, profile, status, done);
    this.state.active = null;
    host.show();
  }

  private cancel(host: ProbeHost): JobId {
    const active = this.state.active;
    if (active !== null) {
      this.cancelRequested = true;
      this.state.active = { ...active, status: 'cancelling' };
      host.show();
      // A probe that no timer moves (the one a page starts with) ends here, a moment later.
      host.later(STEP_MS * 2, () => {
        this.finish(host, String(active.model), String(active.profile), 'cancelled', []);
      });
    }
    return host.newJob('cancel', 'succeeded', { result: { ok: true } }).id;
  }
}

/** The `ControlAction` of a probe action, for a spec that sends one. */
export type ProbeAction = Extract<ControlAction, { action: 'context_probe' }>;
