// The context probe as the window reads it: the `context_probe` component of the dashboard (what
// `GET /context-probe` answers: the probe that runs, the last estimate, the last result) and the
// three actions that move it. The daemon's types are `protocol::context_probe`; the dashboard
// schema keeps the three parts as unread JSON, and this file is their one parse. A part that does
// not read is `null` (the card then says nothing is known), never a guess.
//
// The actions are typed ones of the product service (`ControlAction::ContextProbe`), so each one is
// a job whose refusal words the window shows, and the service writes the daemon's body from them:
// the window sends a model, the preset the model is loaded with and a depth, and no route. A probe
// occupies the model: starting one is only ever sent after the person has said so.
import { z } from 'zod';

import type { ContextProbe, ProductAction } from './types';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const count = z
  .number()
  .nullish()
  .transform((value) => value ?? 0);
const flag = z
  .boolean()
  .nullish()
  .transform((value) => value ?? false);

function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

/** How thorough a probe is: `ProbeProfile`. */
export const PROBE_PROFILES = ['quick', 'deep'] as const;
/** Where a probe that runs is: `ActiveProbeState`. */
export const ACTIVE_STATES = ['queued', 'estimating', 'running', 'cancelling'] as const;
/** How one case went: `ProbeCaseState`. */
export const CASE_STATES = ['ok', 'load_failed', 'spawn_failed', 'command_failed', 'request_failed', 'invalid_context'] as const;
/** What an estimate rests on: `ProbeConfidence`. */
export const CONFIDENCES = ['measured', 'metadata', 'low'] as const;

const ActiveSchema = z.object({
  id: count,
  model: text,
  preset: text,
  profile: word(PROBE_PROFILES),
  status: word(ACTIVE_STATES),
  current_context: maybe(z.number()),
  completed_cases: count,
  ok_cases: count,
  failed_cases: count,
  last_case_context: maybe(z.number()),
  last_reported_context: maybe(z.number()),
  last_case_status: maybe(word(CASE_STATES)),
  output_dir: maybe(z.string()),
});

const EstimateSchema = z.object({
  model: text,
  preset: text,
  configured_context: count,
  metadata_context: maybe(z.number()),
  estimated_context: count,
  confidence: word(CONFIDENCES),
  kv_mib_per_token: count,
  safety_margin_mib: count,
});

const CaseSchema = z.object({
  requested_context: count,
  reported_context: maybe(z.number()),
  status: word(CASE_STATES),
  ready_model_mib: maybe(z.number()),
  after_model_mib: maybe(z.number()),
  decode_tps: maybe(z.number()),
  draft_acceptance: maybe(z.string()),
  log: text,
});

const RunSchema = z.object({
  id: count,
  model: text,
  preset: text,
  profile: word(PROBE_PROFILES),
  /** `completed`, `cancelled`, or `failed` with its reason (and the failure of the step after the run). */
  status: text,
  output_dir: text,
  recommended_context: maybe(z.number()),
  /** The run completed, left nothing undone and found a recommendation. */
  can_apply: flag,
  rows: list(CaseSchema),
});

export type ActiveProbe = z.output<typeof ActiveSchema>;
export type ProbeEstimate = z.output<typeof EstimateSchema>;
export type ProbeCase = z.output<typeof CaseSchema>;
export type ProbeRun = z.output<typeof RunSchema>;
export type ProbeProfile = (typeof PROBE_PROFILES)[number];

/** The three parts of `GET /context-probe`, each `null` when it is absent or does not read. */
export interface ProbeState {
  readonly active: ActiveProbe | null;
  readonly estimate: ProbeEstimate | null;
  readonly result: ProbeRun | null;
}

export const NO_PROBE: ProbeState = { active: null, estimate: null, result: null };

function read<T extends z.ZodType>(schema: T, value: unknown): z.output<T> | null {
  if (value === null || value === undefined) return null;
  const parsed = schema.safeParse(value);
  return parsed.success ? parsed.data : null;
}

/** The probe state of the dashboard's `context_probe`; a daemon that sends none has run no probe. */
export function readProbe(probe: ContextProbe | null): ProbeState {
  if (probe === null) return NO_PROBE;
  return {
    active: read(ActiveSchema, probe.active),
    estimate: read(EstimateSchema, probe.last_estimate),
    result: read(RunSchema, probe.last_result),
  };
}

/** How a finished run ended: the daemon's `status` string, `failed: <reason>` split. */
export type RunEnd =
  | { readonly kind: 'completed' }
  | { readonly kind: 'cancelled' }
  | { readonly kind: 'failed'; readonly reason: string };

export function runEnd(status: string): RunEnd {
  const word = status.trim();
  if (word === 'completed') return { kind: 'completed' };
  if (word === 'cancelled') return { kind: 'cancelled' };
  const reason = word.replace(/^failed:?\s*/, '');
  return { kind: 'failed', reason };
}

// --- the requests ------------------------------------------------------------------------------

/** The preset a probe loads the model with when nothing else names one: the daemon's own default. */
export const DEFAULT_PROBE_PRESET = 'balanced';

/**
 * The preset of a probe of `model`: the preset it runs with now when it is the model that runs, else the
 * catalog's default preset, else the daemon's `balanced`. The preset is always named in the request; the
 * product service never defaults it, so a model with no `balanced` row is not refused for a word the
 * person never chose.
 */
export function probePreset(
  model: string,
  running: { readonly model: string | null; readonly preset: string | null },
  catalogDefault: unknown,
): string {
  if (running.model === model && running.preset !== null && running.preset !== '') return running.preset;
  return typeof catalogDefault === 'string' && catalogDefault.trim() !== '' ? catalogDefault.trim() : DEFAULT_PROBE_PRESET;
}

/** Asks for the estimate of `model` under `preset`: what the free memory and the file's metadata say it can hold. It runs no inference. */
export function estimateAction(model: string, preset: string): ProductAction {
  return { action: 'control', command: { action: 'context_probe', op: 'estimate', model, preset } };
}

/** Starts a probe of `model` under `preset`: it runs inference and occupies the model until it ends. */
export function startAction(model: string, preset: string, depth: ProbeProfile): ProductAction {
  return { action: 'control', command: { action: 'context_probe', op: 'start', model, preset, depth } };
}

/** Asks the running probe to stop. */
export function cancelAction(): ProductAction {
  return { action: 'control', command: { action: 'context_probe', op: 'cancel' } };
}
