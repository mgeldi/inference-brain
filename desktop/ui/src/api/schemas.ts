// The wire documents of the desktop app, parsed once at the edge with zod.
//
// The shapes mirror the daemon's own types (src/protocol/*.rs and src/product/types.rs) and the
// desktop core's (src/desktop/*.rs); the Rust half of the contract is
// `desktop::fixture_contract_tests`, which reads the same scenario files into the real DTOs and
// compares `wire/shell.json` with what the core's own types write. `golden.test.ts` parses the
// daemon's golden files with these, and `wire.test.ts` parses the core's file.
// Every reader is tolerant the way the Rust one is: a key that is missing, or `null` where the
// type has no `Option`, reads as its default; a key this build does not know is ignored; a word
// this build does not know reads as `unknown`. A value of the wrong type is an error.
import { z } from 'zod';

import { ElectricityRateSchema, EnergyStateSchema, SessionCostSchema } from './energy';
import { ProfilePreviewSchema } from './preview';
import { JobSetupSchema, SnapshotPairsSchema } from './pairs';
import { SnapshotRankingSchema } from './ranking';
import { PreflightFactsSchema, type PreflightFacts } from './preflight';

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

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** A closed set of words, the way `wire_enum!` reads one: any other word is `unknown`. */
function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

/** A nested document whose every key has a default: absent and `null` read as the empty document. */
function section<T extends z.ZodType>(schema: T) {
  return z.preprocess((value) => value ?? {}, schema);
}

const str = z.string();
const num = z.number();

// --- words ------------------------------------------------------------------------------------

export const PROCESS_STATES = ['running', 'stopped', 'crashed'] as const;
export const STARTUP_STATES = [
  'starting',
  'main_loop',
  'restoring_cache',
  'ready',
  'failed',
  'unavailable',
  'cancelled',
] as const;
export const TRANSITION_PHASES = [
  'idle',
  'spawning',
  'loading',
  'restoring_cache',
  'ready',
  'failed',
  'stopping',
  'saving_cache',
  'releasing_gpu',
] as const;
export const TRANSITION_STATES = ['idle', 'running'] as const;
export const APPROVAL_STATES = ['disabled', 'running', 'stopped'] as const;
export const HIBERNATION_STATES = [
  'stopped',
  'waking',
  'disabled',
  'loaded',
  'saving',
  'sleeping',
  'leased',
  'unavailable',
  'shutdown',
] as const;
export const RECOVERY_ACTIONS = ['stayed_stopped', 'fallback'] as const;
export const RECOVERY_CAUSES = ['start_failure', 'unexpected_exit'] as const;
// `archived` is the state of a model card: the row of a model whose data was deleted and whose
// knobs stayed ([models.archive] in the catalog). The daemon lists such a row on `GET /models`, never
// on the inference port, and `available` is false with it.
export const AVAILABILITIES = [
  'available',
  'remote',
  'missing',
  'backend-missing',
  'archived',
] as const;
// The verdict of a row's `fit`: the daemon's word, judged by the OOM preflight's rules. A
// daemon that serves no `fit` at all leaves the row's `fit` `null`, which a client reads as "not
// judged": it shows no verdict and judges nothing itself.
export const FIT_VERDICTS = ['gpu', 'system_memory', 'does_not_fit'] as const;
export const HISTORY_STATUSES = ['measured', 'profile-changed', 'unmeasured', 'unavailable'] as const;
export const GATEWAY_AUTHS = ['token', 'off'] as const;
export const JOB_STAGES = [
  'queued',
  'preflight',
  'downloading',
  'verifying',
  'extracting',
  'installing',
  'validating',
  'publishing',
  'preparing',
  'complete',
] as const;
export const JOB_STATUSES = ['queued', 'running', 'succeeded', 'failed', 'cancelled'] as const;
export const CONNECTION_STATES = ['connected', 'lost', 'gone'] as const;

// --- /status ----------------------------------------------------------------------------------

const HibernationPolicySchema = z.looseObject({
  enabled: flag,
  idle_minutes: count,
  max_contexts: count,
  max_cache_bytes: count,
  unsupported_backend: text,
});

const CacheUsageSchema = z.looseObject({
  contexts: count,
  bytes: count,
  error: maybe(str),
  enforcement: maybe(str),
});

const PromptCacheSchema = z.object({
  state: text,
  bytes: count,
  duration_ms: count,
  detail: maybe(str),
});

const LoadProgressSchema = z.object({
  vram_mib: maybe(num),
  expected_mib: maybe(num),
  read_bytes: maybe(num),
  read_bytes_per_s: maybe(num),
});

const StartupSchema = z.object({
  state: word(STARTUP_STATES),
  elapsed_ms: count,
  main_loop_ms: maybe(num),
  slots_idle_ms: maybe(num),
  ready_ms: maybe(num),
  last_marker: maybe(str),
  last_error: maybe(str),
  deadline_exceeded: flag,
  prompt_cache: maybe(PromptCacheSchema),
  progress: maybe(LoadProgressSchema),
});

const ApprovalSchema = z.object({
  state: word(APPROVAL_STATES),
  model: maybe(str),
  port: maybe(num),
  backend: maybe(str),
  pid: maybe(num),
  startup: maybe(StartupSchema),
});

const HolderSchema = z.object({
  id: text,
  holder: text,
  pid: count,
  reason: maybe(str),
  since_ms: count,
});

const LeaseResumeSchema = z.object({
  model: text,
  need_mib: count,
  free_mib: maybe(num),
  stable_ms: count,
});

const LeaseSchema = z.object({
  holders: list(HolderSchema),
  resume: maybe(LeaseResumeSchema),
  /** While leases run: the model the end of the last lease brings back; absent when none was loaded. */
  restores: maybe(str),
});

const RecoverySchema = z.object({
  failed_model: text,
  cause: word(RECOVERY_CAUSES),
  action: word(RECOVERY_ACTIONS),
  fallback_model: maybe(str),
});

const HibernationSchema = z.object({
  policy: maybe(HibernationPolicySchema),
  state: word(HIBERNATION_STATES),
  remembered_model: maybe(str),
  public_port: maybe(num),
  restore_mode: text,
  queued_requests: count,
  running_requests: count,
  admitted_requests: count,
  idle_ms: count,
  cache_usage: maybe(CacheUsageSchema),
  blocked_reason: maybe(str),
  // Whether the sleep that parked the model kept its conversation (written only when it did).
  conversation_kept: flag,
});

const ConfigurationSchema = z.object({
  generation: count,
  last_error: maybe(str),
  pending: flag,
  // The files the daemon runs on, as it resolved them (control socket only, never the public port).
  catalog_path: maybe(str).optional(),
  local_config_path: maybe(str).optional(),
  user_catalog_path: maybe(str).optional(),
});

export const TransitionSchema = z.object({
  generation: count,
  phase: word(TRANSITION_PHASES),
  requested_model: maybe(str),
  active_model: maybe(str),
  error: maybe(str),
  state: word(TRANSITION_STATES),
  action: maybe(str),
});

const DegradedSchema = z.object({
  lifecycle_worker_panics: count,
  last_panic: maybe(str),
});

const GatewayRequestsSchema = z.object({
  started: count,
  finished: count,
  failed: count,
  in_flight: count,
  usage_answers: count,
  prompt_tokens: count,
  completion_tokens: count,
  started_1m: count,
  started_10m: count,
  started_1h: count,
});

/** Why an engine's request figures are not read: the daemon's stable word and its sentence (`TelemetryGapDto`). */
const TelemetryGapSchema = z.object({ code: text, reason: text });

/**
 * What a backend kind declares about its request telemetry: the source its figures come
 * from, or the reason it gives none. `GET /status` states it for the model that runs; the product
 * snapshot states it for every kind (`BackendSupport::request_telemetry`).
 */
export const TelemetryDeclarationSchema = z.object({
  source: maybe(str),
  gap: maybe(TelemetryGapSchema),
});

const RequestTelemetrySchema = z.object({
  model: maybe(str),
  source: maybe(str),
  gap: maybe(TelemetryGapSchema),
  gateway: section(GatewayRequestsSchema),
});

export const StatusSchema = z.object({
  state: word(PROCESS_STATES),
  model: maybe(str),
  preset: maybe(str),
  /** The running launch's line loads draft layers (Strata's `--mtp`); written only when true. */
  draft_layers: z.boolean().optional().default(false),
  port: maybe(num),
  backend_port: maybe(num),
  hibernation: section(HibernationSchema),
  backend: maybe(str),
  pid: maybe(num),
  pid_start_time: maybe(num),
  process_generation: maybe(num),
  approval: section(ApprovalSchema),
  fallback_model: text,
  recovery: maybe(RecoverySchema),
  lease: section(LeaseSchema),
  last_event: text,
  log_dir: maybe(str),
  last_crash_log_dir: maybe(str),
  startup: maybe(StartupSchema),
  request_telemetry: section(RequestTelemetrySchema),
  configuration: maybe(ConfigurationSchema),
  transition: maybe(TransitionSchema),
  degraded: maybe(DegradedSchema),
});

// --- /models ----------------------------------------------------------------------------------

const PerformanceHistorySchema = z.looseObject({
  model: text,
  status: word(HISTORY_STATUSES),
  profile: maybe(z.looseObject({ id: text, label: text, source: text })),
  history: maybe(
    z.looseObject({
      prompt_tps: maybe(num),
      decode_tps: maybe(num),
      prompt_tokens: count,
      decode_tokens: count,
      prompt_seconds: count,
      decode_seconds: count,
      sessions: count,
      last_used_ms: maybe(num),
    }),
  ),
  peak_vram_mib: maybe(num),
  other_profiles: count,
  /** What a million answer tokens of this model cost in energy (and money, at the daemon's price); absent until it has answered while being measured. */
  electricity_rate: maybe(ElectricityRateSchema),
  error: maybe(z.looseObject({ code: maybe(str), message: text })),
});

// The parts of a row's estimate, in MiB, placed where its launch puts them: the arithmetic of the
// daemon's `launch::estimate` over the default launch's plan, so a client that stacks the parts of a
// resident launch has the row's `vram_estimate_mib`. The card's share of an offloading launch's
// weights is no figure the daemon has, and stays `null`; its cache at the launch's precision, its
// projector on the card, and the engine's allowance stand on the card. `projector_mib` is `null`
// for a launch that loads a projector whose file the daemon could not weigh, and then the row has
// no estimate at all and its verdict is `unknown`.
export const FitSplitSchema = z.object({
  weights_gpu_mib: maybe(num),
  weights_ram_mib: maybe(num),
  kv_mib: maybe(num),
  projector_mib: maybe(num),
  overhead_mib: maybe(num),
});

// The `fit` object of a model row: the verdict the daemon judged, and the parts it judged. The card
// it judged against stands once in the list (`fit_machine`), not on every row.
export const FitSchema = z.object({
  verdict: word(FIT_VERDICTS),
  split: maybe(FitSplitSchema),
  // A placed Pack row whose launch charges more Windows commit than is free: it may start, with almost no reservation left.
  commit_tight: maybe(z.object({ needs_mib: num, free_mib: num })).optional(),
  // A placed Pack row that states less screen reserve than the setup writes for this card: the verdict stays.
  reserve_short: maybe(z.object({ stated_mib: num, floor_mib: num })).optional(),
});

// The card the list's verdicts were judged against. `GET /models` carries it inside the list, as of
// the publish that wrote the list; the dashboard serves it again beside `gpu`, outside the
// list a poll may hold back, so the copy at the dashboard's top level is the card of the poll. A
// figure the host did not report is `null`, never a zero and never a guess.
export const FitMachineSchema = z.object({
  gpu_budget_mib: maybe(num),
  gpu_total_mib: maybe(num),
  gpu_held_by_model_mib: maybe(num),
});

/** `[models.source]` of a row: where a downloaded file came from, so a card can be asked again. */
export const ModelSourceSchema = z.object({
  repo: text,
  revision: maybe(str),
  files: list(str),
  sha256: list(str),
});

export const ModelRowSchema = z.object({
  key: text,
  display_name: text,
  file: text,
  model_ref: maybe(str),
  alias: text,
  purpose: text,
  context: count,
  parallel_slots: maybe(num),
  slot_context: maybe(num),
  effective_slots: maybe(num),
  slot_policy: maybe(str),
  quant: text,
  kv: text,
  backend: text,
  backend_kind: text,
  engine_family: text,
  backend_runtime: text,
  backend_program: maybe(str),
  hint: text,
  traits: list(str),
  capabilities: list(str),
  routing_status: text,
  preferred_roles: list(str),
  task_horizons: list(str),
  architecture: text,
  active_parameters_b: maybe(num),
  // The model's TOTAL parameters in billions, read by the daemon from the header of the row's GGUF
  // file (`general.size_label`, a parameter count, or the sum of the tensors). Absent when the
  // artifact is no GGUF, is not on this PC, or states no size: the window then falls back to the
  // catalog's `active_parameters_b`.
  total_parameters_b: maybe(num),
  speed_tier: text,
  availability: word(AVAILABILITIES),
  available: flag,
  // The card's own keys, present with `availability: 'archived'`: when the data went, how much it
  // freed, and where the file came from. `source` rides a row of a download that never archived.
  archived_at: maybe(str),
  freed_bytes: maybe(num),
  source: maybe(ModelSourceSchema),
  artifact_available: flag,
  backend_executable: flag,
  local_path: maybe(str),
  artifact_bytes: maybe(num),
  offloads_weights: flag,
  vram_estimate_mib: maybe(num),
  // The daemon's verdict on this row's launch against this machine, with the parts of the estimate
  // where the launch places them. `null` from a daemon that publishes no model list of its
  // own (the supervisor's cached document) and from every older daemon: a reader of `null` says that
  // the fit is not known, and does not judge the row from `vram_estimate_mib`.
  fit: maybe(FitSchema),
  runtime_mode_profile: maybe(str),
  performance_history: maybe(PerformanceHistorySchema),
});

const RoleSchema = z.object({ model: text, mode: maybe(str) });

export const ModelsSchema = z.object({
  default_model: text,
  history_persistence: maybe(
    z.looseObject({
      status: text,
      path: maybe(str),
      last_saved_ms: maybe(num),
      dirty: flag,
      error: maybe(z.looseObject({ code: maybe(str), message: text })),
    }),
  ),
  models: list(ModelRowSchema),
  roles: z
    .record(z.string(), RoleSchema)
    .nullish()
    .transform((value) => value ?? {}),
  fit_machine: maybe(FitMachineSchema),
});

// --- the other dashboard components (no DTO in the daemon: this is their single parse) ---------

const ProcessSchema = z.looseObject({
  state: text,
  model: maybe(str),
  preset: maybe(str),
  mode: maybe(str),
  backend: maybe(str),
  pid: maybe(num),
  port: maybe(num),
  program: maybe(str),
  args: list(str),
  launch_params: z
    .record(z.string(), z.unknown())
    .nullish()
    .transform((value) => value ?? {}),
});

const SlotSchema = z.looseObject({
  id: count,
  n_ctx: count,
  speculative: flag,
  is_processing: flag,
  id_task: maybe(num),
  n_prompt_tokens: maybe(num),
  n_prompt_tokens_processed: maybe(num),
  n_prompt_tokens_cache: maybe(num),
});

export const RuntimeSchema = z.looseObject({
  primary: section(ProcessSchema),
  approval: section(ProcessSchema),
  slots: list(SlotSchema),
  slots_error: maybe(str),
});

/**
 * The `preflight_facts` key of one event: the memory check's figures, which only a
 * `preflight_warning` writes (docs/control-api.md, "Memory preflight"). Read as leniently as the
 * daemon's own reader of the same object: anything that is not an object naming a model — an
 * event of a daemon that predates the key, a figure of a shape this build cannot read — reads as
 * absent, and the window answers with the daemon's sentence. It never fails the dashboard parse.
 */
function preflightFactsOf(value: unknown): PreflightFacts | null {
  const parsed = PreflightFactsSchema.safeParse(value);
  return parsed.success && parsed.data.model !== '' ? parsed.data : null;
}

export const EventsSchema = z.object({
  events: list(
    z.looseObject({
      id: count,
      timestamp_ms: count,
      kind: text,
      severity: text,
      message: text,
      model: maybe(str),
      pid: maybe(num),
      duration_ms: maybe(num),
      preflight_facts: z.unknown().transform(preflightFactsOf).optional(),
    }),
  ),
});

const RecentRequestSchema = z.looseObject({
  ended_ms: count,
  prompt_tokens: count,
  cached_tokens: count,
  output_tokens: count,
  ttft_ms: maybe(num),
  /** The engine's own time reading this request's prompt, in milliseconds; absent where it reports none. */
  prompt_ms: maybe(num),
  decode_tps: maybe(num),
  duration_ms: count,
  approximate: flag,
});

/**
 * `GET /telemetry/requests`: the launch's finished requests past the last few, newest first
 * (`src/request_history.rs`). The speed card of a range over more than the last few requests reads
 * its generation speeds out of this, which is why it is a read of its own: a dashboard poll that
 * only moves carries none of it.
 */
export const TelemetryRequestsSchema = z.object({
  generation: maybe(num),
  /** How many requests the daemon keeps: a range that reaches this number counts a floor. */
  kept: count,
  requests: list(RecentRequestSchema),
});

export const TelemetrySchema = z.looseObject({
  available: flag,
  stale: flag,
  source: text,
  model: maybe(str),
  pid: maybe(num),
  lifecycle_generation: maybe(num),
  uptime_ms: maybe(num),
  current: section(
    z.looseObject({
      phase: maybe(str),
      processing_requests: maybe(num),
      queued_requests: maybe(num),
      prompt_tps: maybe(num),
      decode_tps: maybe(num),
    }),
  ),
  totals: section(z.looseObject({ generated_tokens: maybe(num), context_peak_tokens: maybe(num) })),
  averages: section(
    z.looseObject({
      prompt_tps: maybe(num),
      decode_tps: maybe(num),
      cache_reuse_ratio: maybe(num),
      mtp_acceptance_ratio: maybe(num),
    }),
  ),
  recent_requests: list(RecentRequestSchema),
  window_1h: maybe(z.looseObject({})),
  energy_since_load_j: maybe(num),
  cpu_energy_since_load_j: maybe(num),
  active_energy_since_load_j: maybe(num),
  cpu_active_energy_since_load_j: maybe(num),
  active_seconds_since_load: maybe(num),
  /** The running launch's rate per million answer tokens, priced by the daemon. */
  electricity_rate: maybe(ElectricityRateSchema),
  /** What the launch has used so far in money, CPU and GPU, at the daemon's current price. */
  energy_cost_since_load: maybe(SessionCostSchema),
  error: maybe(z.looseObject({})),
});

export const GpuSchema = z.looseObject({
  available: flag,
  cached: flag,
  index: count,
  name: text,
  gpu_utilization_pct: maybe(num),
  memory_utilization_pct: maybe(num),
  memory_total_mib: maybe(num),
  memory_used_mib: maybe(num),
  memory_free_mib: maybe(num),
  temperature_c: maybe(num),
  power_draw_w: maybe(num),
  power_limit_w: maybe(num),
  model_pid: maybe(num),
  model_memory_mib: maybe(num),
  /** What the model's processes hold in system memory: the scope's resident figure, else the family's `VmRSS`. */
  model_rss_mib: maybe(num),
  /** What of the model's **own files** the backend has mapped, read of the kernel's `smaps`; `null` when the host cannot say. */
  model_mapped_mib: maybe(num),
  /** Of that, what is not in RAM now and is read from the disk when the engine touches it; `null` with the key above. */
  model_disk_only_mib: maybe(num),
  approval_pid: maybe(num),
  approval_memory_mib: maybe(num),
  /**
   * The running model's share of the card as the daemon attributed it (`gpu::model_share`): the
   * reported figure, else the rise of this launch's load, else its estimate; `null` with no model.
   */
  model_share_mib: maybe(num),
  /** Where `model_share_mib` came from. */
  model_share_source: word(['reported', 'load_rise', 'estimate'] as const),
  /** The same of system memory. */
  model_ram_share_mib: maybe(num),
  model_ram_share_source: word(['reported', 'load_rise', 'estimate'] as const),
  throttle: list(str),
  energy_mj: maybe(num),
  processes: list(
    z.looseObject({
      pid: count,
      name: text,
      used_mib: count,
      is_model: flag,
      /** The lease holder the process belongs to: the holder's process or a descendant of it (the daemon walks the parents, LB1). Absent for every other process and from a daemon that does not say. */
      lease_holder: maybe(str).optional(),
    }),
  ),
});

export const ContextProbeSchema = z.looseObject({
  active: maybe(z.unknown()),
  last_estimate: maybe(z.unknown()),
  last_result: maybe(z.unknown()),
  output_root: maybe(str),
});

/**
 * What the daemon reads of the machine it runs on (`src/protocol/host.rs`): the CPU package's
 * power, and the machine's memory. Both memory figures are the whole machine — every process on
 * it — read once a publish from the kernel's own file: `memory_used_mib` is the installed size
 * less `MemAvailable`, so the page cache is not counted. A system the kernel says nothing of
 * (a Windows host) answers neither, and a kernel with no `MemAvailable` line answers the total
 * alone; an unknown figure is absent from the document, never a zero.
 */
export const HostSchema = z.looseObject({
  cpu_power_w: maybe(num),
  cpu_source: maybe(str),
  /** The machine's installed memory in MiB (`MemTotal`). */
  memory_total_mib: maybe(num),
  /** What stands in use of it, in MiB: the total less `MemAvailable`. */
  memory_used_mib: maybe(num),
});

/** `GET /dashboard`, with the model list always whole (the shell merges the `unchanged` marker). */
export const DashboardSchema = z.object({
  status: StatusSchema,
  models: ModelsSchema,
  models_revision: maybe(num),
  runtime: maybe(RuntimeSchema),
  events: maybe(EventsSchema),
  telemetry: maybe(TelemetrySchema),
  gpu: maybe(GpuSchema),
  fit_machine: maybe(FitMachineSchema),
  context_probe: maybe(ContextProbeSchema),
  host: maybe(HostSchema),
  /** The energy ledger's state: the price in force, the sensors, whether the history can be kept. Absent on a daemon without a ledger. */
  energy: maybe(EnergyStateSchema),
  generation: maybe(num),
  revision: maybe(num),
  sampled_at_ms: maybe(num),
  configuration: maybe(ConfigurationSchema),
  transition: maybe(TransitionSchema),
});

// --- the other reads ----------------------------------------------------------------------------

const HistorySampleSchema = z.object({
  t_ms: count,
  prompt_tps: maybe(num),
  decode_tps: maybe(num),
  prompt_s: maybe(num),
  decode_s: maybe(num),
  gpu_util: maybe(num),
  power_w: maybe(num),
  energy_mj: maybe(num),
  generated: maybe(num),
});

/** `GET /telemetry/history`: one hour of 5 s samples of the current launch. */
export const TelemetryHistorySchema = z.object({
  interval_ms: count,
  generation: maybe(num),
  samples: list(HistorySampleSchema),
});

/** `GET /gateway`: where the public port stands. Never the token. */
export const GatewayInfoSchema = z.object({
  listening: flag,
  address: text,
  port: count,
  auth: word(GATEWAY_AUTHS),
  lan_exposed: flag,
});

// --- the product snapshot (src/product/types.rs) ---------------------------------------------------

const JsonRecord = z.record(z.string(), z.unknown());

export const JobSnapshotSchema = z.object({
  id: str,
  label: str,
  stage: word(JOB_STAGES),
  status: word(JOB_STATUSES),
  progress: maybe(num),
  downloaded_bytes: num,
  total_bytes: maybe(num),
  message: str,
  log_path: str,
  error: maybe(str),
  result: maybe(z.unknown()),
  /** How far the one-button setup has got: only the driver job of that setup carries it (`pairs.ts`). */
  setup: JobSetupSchema,
});

export const RuntimeRegistrationSchema = z.object({
  id: str,
  backend: str,
  label: str,
  version: str,
  program: str,
  runtime_dir: maybe(str),
  ownership: word(['managed', 'adopted', 'configured']),
  source: maybe(str),
  integrity: maybe(str),
  previous: list(
    z.object({
      version: str,
      program: str,
      runtime_dir: maybe(str),
      source: maybe(str),
      integrity: maybe(str),
    }),
  ),
});

/**
 * Whether the catalog file the product service edits is there (src/product/types.rs): `missing`
 * carries the path `paths.catalog` names, and the service makes no catalog for it. A snapshot that
 * leaves the key out is `present`, as the Rust reader takes it.
 */
export const CatalogStateSchema = z.discriminatedUnion('state', [
  z.object({ state: z.literal('present') }),
  z.object({ state: z.literal('missing'), path: str }),
]);

export const ProductSnapshotSchema = z.object({
  paths: z.object({
    root: str,
    catalog: str,
    state: str,
    credentials: str,
    runtimes: str,
    models: str,
    staging: str,
    downloads: str,
    logs: str,
    feeds: str,
    socket: str,
  }),
  catalog: z.object({
    toml: str,
    settings: JsonRecord,
    models: z.array(
      z.object({
        key: str,
        display_name: str,
        backend: str,
        runtime_id: str,
        artifact: str,
        model_ref: maybe(str),
        context: num,
        available: z.boolean(),
        /**
         * The modified time of the row's file on this PC, in Unix milliseconds: the date its
         * weights arrived (`ModelSummary::artifact_modified_ms` of the library). `null` for a remote
         * row, a file that is not here and a file whose time cannot be read; the model list puts
         * those last when it sorts by date.
         */
        artifact_modified_ms: maybe(num),
        /**
         * What is wrong with the row's model file when it is named like a GGUF and is none, or not
         * a whole one: `empty`, `not_gguf`, `unreadable`, `truncated` (`model_file::soundness`).
         * Absent for a file that holds; such a card is not ready, and a start of it is refused
         * before anything is stopped.
         */
        file_fault: maybe(str),
        fields: JsonRecord,
      }),
    ),
    configured: z.boolean(),
  }),
  runtimes: z.array(RuntimeRegistrationSchema),
  hardware: z.object({
    os: str,
    architecture: str,
    cpu_threads: num,
    cpu_name: maybe(str),
    memory_bytes: maybe(num),
    gpu: z.array(z.object({ name: str, memory_mib: maybe(num), driver: maybe(str), compute_cap: maybe(str) })),
    tools: z.array(z.object({ name: str, path: maybe(str) })),
    notes: z.array(str),
  }),
  support: z.array(
    z.object({
      backend: str,
      platform: word(['linux', 'windows', 'other']),
      adapter_present: z.boolean(),
      native_supported: z.boolean(),
      install_available: z.boolean(),
      locally_qualified: z.boolean(),
      model_formats: z.array(str),
      requirements: z.array(str),
      limitations: z.array(str),
      /** What the kind declares about its request telemetry; `null` from a shell that does not say. */
      request_telemetry: maybe(TelemetryDeclarationSchema),
      /** The engine's official project page; `null` where none is confirmed (and from a shell older than the field). */
      project_url: maybe(str),
    }),
  ),
  jobs: z.array(JobSnapshotSchema),
  status: maybe(StatusSchema),
  doctor: maybe(
    z.object({
      valid: z.boolean(),
      checks: z.array(z.object({ name: str, passed: z.boolean(), detail: str })),
      output: str,
      /** The strict check's findings as rows (`PreflightIssue` of the library): one per model the verdict names, each with the reason as a stable `code` the window words in its own language, the file the reason names, and the daemon's own sentence beside it. Absent from an older shell's report, which is no rows. */
      issues: list(z.object({ model: str, code: str, path: maybe(str), text: str })),
    }),
  ),
  last_error: maybe(str),
  owns_supervisor: z.boolean(),
  attached_lifecycle_allowed: z.boolean(),
  autostart_enabled: flag,
  /** Why "Start at login" is not on although its setting is (`AutostartIssue` of the library); `null` while it is on and while it is off, and from a shell that does not say. */
  autostart_issue: z.enum(['foreign_entry', 'build_folder', 'disabled', 'missing']).nullish().transform((value) => value ?? null),
  /** The line to add to the compositor's own startup list while the session runs no XDG autostart entries (`ManualStart` of the library); `null` where the entry works, where that cannot be told, and from a shell that does not say. */
  autostart_manual: z
    .object({ list: z.enum(['hyprland', 'hyprland_lua', 'sway', 'niri', 'other']), line: str })
    .nullish()
    .transform((value) => value ?? null),
  catalog_state: CatalogStateSchema.nullish().transform((value) => value ?? ({ state: 'present' } as const)),
  /** Every engine in order of recommendation, with the reasons and the way it gets onto the PC (`engine_recommendation`). */
  engine_ranking: SnapshotRankingSchema,
  /** The model and engine pairs the setup recommends for this PC, one list per purpose (`pairs`). */
  pairs: SnapshotPairsSchema,
});

// --- what the shell tells the window --------------------------------------------------------------

export const ConnectionStateSchema = z.enum(CONNECTION_STATES);

export const WindowStateSchema = z.object({ visible: z.boolean(), focused: z.boolean() });

/** The notices of src/desktop/events.rs: an object with a snake_case `kind` and its variant's fields. */
export const NoticeSchema = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('model_stopped_from_outside'), model: str }),
  z.object({ kind: z.literal('model_reloaded'), model: str }),
  z.object({ kind: z.literal('resume_gave_up'), model: str }),
  /** The last words a daemon this core started left in its log folder, when it left some of that run (src/desktop/events.rs: `Notice::DaemonGone`). */
  z.object({ kind: z.literal('daemon_gone'), reason: str.optional() }),
  z.object({ kind: z.literal('daemon_stopped_by_user') }),
  z.object({ kind: z.literal('prefs_restored'), path: str }),
  z.object({ kind: z.literal('token_regenerated') }),
  z.object({ kind: z.literal('poll_failed'), message: str }),
  /** A download left its verified file and no row: told once per job by the core. */
  z.object({ kind: z.literal('download_not_added'), job: str, file: str }),
  /** The first daemon could not be started: the shell notes it; the setup says it in its own words. */
  z.object({ kind: z.literal('daemon_start_failed'), message: str }),
]);

/**
 * `ui.toml` as the core writes it (src/desktop/prefs.rs): the words are the Rust types'. `theme`
 * is `system` (the desktop's own setting) and `reduced_motion` a boolean: `false` leaves the
 * motion to the desktop's `prefers-reduced-motion`, `true` turns it off.
 */
export const UiPrefsSchema = z.object({
  language: z.enum(['auto', 'en', 'de']).catch('auto'),
  theme: z.enum(['system', 'dark', 'light']).catch('system'),
  contrast: z.enum(['normal', 'high']).catch('normal'),
  mode: z.enum(['simple', 'expert']).catch('simple'),
  models_view: z.enum(['cards', 'list']).catch('cards'),
  /**
   * The order of the model inventory (`src/screens/models/list.ts` lists the same words): `recommended`
   * puts the models that run well on this PC first, the one with the most total parameters among
   * them first; `fit` is the daemon's verdict, and within a verdict the most parameters first;
   * `decode` and `prompt` are the average speeds measured on this PC, fastest first, with the models
   * not measured yet last; `newest` and `oldest` read the date the model's file arrived on this PC —
   * `artifact_modified_ms` of the catalog row — and a row without one is listed last. A word a build
   * does not know is the default of a new install, `recommended`.
   */
  models_sort: z.enum(['recommended', 'fit', 'decode', 'prompt', 'name', 'size', 'newest', 'oldest']).catch('recommended'),
  /**
   * How large the window draws (`src/desktop/prefs.rs`: 90 / 100 / 125 %). It is the webview's
   * zoom, not a font size: in the desktop shell the Rust side gives the factor to the webview at
   * the start and at every change; the fixture build scales its own root, which is what a
   * screenshot of the fixture shows.
   */
  ui_size: z.enum(['compact', 'standard', 'large']).catch('standard'),
  reduced_motion: z.boolean().catch(false),
  wizard_done: z.boolean().catch(false),
  /**
   * What one kilowatt hour cost in an older window's preferences; `null` is none (src/desktop/energy_price.rs: 0 to 10). The price
   * lives in the background service now (`dashboard.energy.tariff`, `set_tariff`): the core reads this once to hand it over and
   * then clears it, and no screen reads it.
   */
  energy_price: z.number().min(0).max(10).nullable().catch(null),
  /** The currency of the older `energy_price`: three capital letters. */
  energy_currency: z
    .string()
    .regex(/^[A-Z]{3}$/)
    .catch('EUR'),
});

/**
 * The language `auto` follows in this session (`SessionLanguage` of src/desktop/prefs.rs): the shell
 * reads it from the session's locale, as the tray does, and the window resolves `auto` with it.
 */
export const SessionLanguageSchema = z.enum(['en', 'de']);

// --- the credentials ------------------------------------------------------------------------------

/** Whether the operating-system store answered the shell's questions (src/desktop/credentials.rs). */
export const KEYRING_STATES = ['available', 'unavailable'] as const;

/**
 * The credentials the product uses and what the store says of each, by name, never by value: the
 * names are sorted, `stored` is `null` where the store could not say (a locked keyring leaves every
 * name after the first unanswered one `null`). A word this build does not know reads as
 * `unavailable`, because then nothing is known.
 */
export const CredentialsViewSchema = z.object({
  keyring: z.enum(KEYRING_STATES).catch('unavailable'),
  entries: z.array(z.object({ name: str, stored: z.boolean().nullable().catch(null) })),
});

// --- a scenario file ------------------------------------------------------------------------------

/** One file of `src/api/scenarios/`: everything the fixture API answers with, in the wire shapes. */
export const ScenarioSchema = z.object({
  scenario: str,
  summary: str,
  connection: ConnectionStateSchema,
  dashboard: DashboardSchema.nullable(),
  gateway: GatewayInfoSchema.nullable(),
  telemetry_history: TelemetryHistorySchema.nullable(),
  request_history: TelemetryRequestsSchema.nullable(),
  product: ProductSnapshotSchema,
  preview: ProfilePreviewSchema.nullable(),
});
