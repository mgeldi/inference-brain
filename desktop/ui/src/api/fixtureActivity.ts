// The Activity reads of the fixture build: the leases that ended, the gateway's other counters, a
// log that keeps growing, a persisted day of samples (`activity.ts`) and, on request, an hour of
// noisy speed. The answers are built from the present, so the times in a screenshot are always
// "today" and "yesterday" of the machine that takes it. Fixture-only: nothing here is in the
// production bundle.
//
// Options (read from the page's query string, apart from `FixtureOptions` so that this screen adds
// nothing to the shared parser):
//   ?activity=off   a daemon with none of these reads (the screen says what it cannot tell)
//   ?history=day    a daemon that keeps a day of samples, with the gaps of the leases in it
//   ?speed=noisy    an hour of realistic decode speed: bursts of 0–230 tok/s with idle gaps, so
//                   zoom, trend and the breaks over idle time can be seen (peak 227.5)
//   ?logs=off       a daemon that has no log read
//   ?events=start   the daemon's events of one fresh model start laid over the scenario's own: the
//                   start, its readiness marker, the scope the process was placed in, the memory of
//                   the last conversation coming back, and the note of a build that saves it
//                   synchronously — the lines the owner read as events.
//   ?events=image   the public port's refusal of an image for a model that runs with images off
//                   (`gateway_image_refused`), laid over the scenario's own events
// (`?price=none`, the daemon's tariff, and `?energy=`, its ledger, are read by `fixtureEnergy.ts`.)
import {
  GatewayCountersSchema,
  LeaseHistorySchema,
  LogTailSchema,
  type ActivityApi,
  type GatewayCounters,
  type LeaseHistory,
  type LogTail,
} from './activity';
import type { Dashboard, DaemonEvents, Telemetry, TelemetryHistory } from './types';
import type { PreflightFacts } from './preflight';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

/** What the fixture needs to know of the page it is part of. */
export interface ActivityHost {
  /** The present. */
  now(): number;
  /** When the lease that lasts began, or `null` when no lease is active. */
  leaseSinceMs(): number | null;
}

export interface ActivityOptions {
  readonly activity: 'on' | 'off';
  readonly history: 'hour' | 'day';
  /** `noisy` replaces the hour of samples with a realistic noisy decode speed (see below). */
  readonly speed: 'plain' | 'noisy';
  /**
   * What the engine tells of its finished requests: `keep` the scenario's own, `off` an engine that
   * reports no per-request figures at all (the speed card then falls back to the 5-second samples),
   * and `agent` the traffic of the owner's machine — a 300K-token context that is 99,9 % cache, so
   * every request reads a couple of hundred new tokens and answers at 145-238 tokens per second.
   */
  readonly requests: 'keep' | 'off' | 'agent';
  readonly logs: 'on' | 'off';
  /** `start` lays the events of one fresh model start over the scenario's own. */
  readonly events: 'plain' | 'start' | 'image';
}

function pick<const T extends readonly string[]>(allowed: T, value: string | null, fallback: T[number]): T[number] {
  return allowed.find((candidate) => candidate === value) ?? fallback;
}

/** The options of a query string; a missing or unknown value is the default. */
export function activityOptions(search: string): ActivityOptions {
  const query = new URLSearchParams(search);
  return {
    activity: pick(['on', 'off'] as const, query.get('activity'), 'on'),
    history: pick(['hour', 'day'] as const, query.get('history'), 'hour'),
    speed: pick(['plain', 'noisy'] as const, query.get('speed'), 'plain'),
    requests: pick(['keep', 'off', 'agent'] as const, query.get('requests'), 'keep'),
    logs: pick(['on', 'off'] as const, query.get('logs'), 'on'),
    events: pick(['plain', 'start', 'image'] as const, query.get('events'), 'plain'),
  };
}

/**
 * The figures of the memory check the start below warned with, as the daemon's `preflight_facts`
 * writes them: the mockup's card of 32 GB (32 768 MiB), the launch's 24.6 GB and the 22.7 GB the new
 * model will have once the running one lets go — the same MiB figures the preflight modal's test
 * names (`screens/preflight/__tests__/preflight.test.ts`). `engine_holds_mib` is what the model that
 * stops holds of that, counted as free for the new one.
 */
function warnedFacts(model: string): PreflightFacts {
  return {
    model,
    estimate_mib: 25_190,
    available_mib: 23_245,
    weights_mib: 16_896,
    vram_total_mib: 32_768,
    ram_total_mib: 94_208,
    engine_holds_mib: 5_523,
  };
}

/**
 * The events of one fresh model start, newest last, as the daemon writes them (`src/readiness.rs`,
 * `src/supervisor/process_logs.rs`, the cache): the memory check that warned of the start, the start
 * of the model, its readiness marker, the systemd scope its process was placed in, the conversation
 * memory that came back, the note of a build that saves that memory synchronously. The last three
 * are lines a person never needs to read, which is why the window answers with words of its own and
 * keeps these in the logs. The check is the one event that carries figures beside its sentence
 * (`preflight_facts`), and the window words them in its own language.
 */
export function startEvents(now: number, model: string): DaemonEvents {
  const line = (
    id: number,
    agoMs: number,
    kind: string,
    severity: string,
    message: string,
    durationMs: number | null = null,
    preflightFacts: PreflightFacts | null = null,
  ): DaemonEvents['events'][number] => ({
    id,
    timestamp_ms: now - agoMs,
    kind,
    severity,
    message,
    model,
    pid: 4242,
    duration_ms: durationMs,
    preflight_facts: preflightFacts,
  });
  return {
    events: [
      line(901, 60_000, 'preflight_warning', 'warn', `model ${model} may not fit: it needs about 25190 MiB of VRAM and 23245 MiB are available to it`, null, warnedFacts(model)),
      line(902, 45_000, 'model_started', 'info', `started model=${model} preset=balanced port=8081 pid=4242`, 12_773),
      line(903, 44_800, 'startup_marker', 'info', 'startup_marker=ready elapsed_ms=12773'),
      line(904, 44_600, 'backend_scoped', 'info', `${model} (pid 4242) runs in its own systemd scope inference-brain-backend-4242.scope`),
      line(905, 43_000, 'prompt_cache_restored', 'info', `${model} state=restored bytes=1843200 elapsed_ms=1900`, 1900),
      line(906, 42_900, 'prompt_cache_writeback_unavailable', 'info', 'this Strata build saves the conversation memory synchronously (the faster way is not qualified for it)', null),
      line(907, 20_000, 'gateway_request_routed', 'info', `routed POST /v1/chat/completions to ${model}`, null),
    ],
  };
}

/** The refusal of an image for `model`, which runs with images off, as the daemon logs it. */
export function imageEvents(now: number, model: string): DaemonEvents {
  const said = `${model} runs with images off, so it cannot read the image in this request. Switch on "Understand images (Vision)" on the model's page in Inference Brain, or send the request without the image.`;
  return {
    events: [
      {
        id: 951,
        timestamp_ms: now - 90_000,
        kind: 'gateway_image_refused',
        severity: 'warn',
        message: `public inference port 8083 refused a request that carries an image: ${said}`,
        model,
        pid: null,
        duration_ms: null,
        preflight_facts: null,
      },
    ],
  };
}

// --- the engine's finished requests -----------------------------------------------------------------

/** One minute, the step of the fixture's clock. */
/** The requests the daemon publishes with every poll, and the ledger it keeps past them. */
export const AGENT_RING = 32;
export const AGENT_LEDGER = 240;
/** The newest request of each list, and the step between two of them. */
/** The newest request of each list, and the step between two of them: the ring is the newest part
 *  of the ledger, as it is on a real daemon. */
export const AGENT_RING_AGO_MS = 1_000;
export const AGENT_LEDGER_AGO_MS = 1_000;
export const AGENT_STEP_MS = 15_000;

/**
 * The traffic of a machine that runs an agent: every request carries a context of ~300K tokens, of
 * which 99,9 % is the prompt cache, so it reads ~160 new tokens and answers at 145-238 tokens per
 * second at that depth (`prompt_ms` is the engine's own time of reading the new part). `count` of
 * them, newest first, `stepMs` apart, the newest `agoMs` before `now`: the ring of the last 32 and
 * the hour-long ledger the daemon keeps, from one rule. Deterministic: index arithmetic, no random.
 */
export function agentRequests(now: number, count: number, agoMs: number, stepMs: number): Telemetry['recent_requests'] {
  const PREFILL_TPS = 5_600;
  return Array.from({ length: count }, (_, index) => {
    const depth = 300_000 + 250 * (index % 11);
    const fresh = 120 + 5 * (index % 21);
    const answered = 180 + 20 * (index % 7);
    const readMs = (fresh / PREFILL_TPS) * 1000;
    const decodeTps = 145 + 3 * (index % 31);
    return {
      ended_ms: now - agoMs - index * stepMs,
      prompt_tokens: depth,
      cached_tokens: depth - fresh,
      output_tokens: answered,
      ttft_ms: Math.round(readMs + 5),
      prompt_ms: Math.round(readMs * 10) / 10,
      decode_tps: decodeTps,
      duration_ms: Math.round(readMs + (answered / decodeTps) * 1000),
      approximate: false,
    };
  });
}

/**
 * The dashboard with the requests the page asks for: `off` leaves the engine with no per-request
 * figures, `agent` gives it the 32 last requests of the agent's traffic and the hour's ledger of
 * 240 of them, both standing on `now` so the ranges of the page hold them.
 */
export function requestsFixture(dashboard: Dashboard, mode: 'keep' | 'off' | 'agent', now: number): Dashboard {
  if (mode === 'keep' || dashboard.telemetry === null) return dashboard;
  const telemetry = dashboard.telemetry;
  if (mode === 'off') return { ...dashboard, telemetry: { ...telemetry, recent_requests: [] } };
  return {
    ...dashboard,
    telemetry: {
      ...telemetry,
      recent_requests: agentRequests(now, AGENT_RING, AGENT_RING_AGO_MS, AGENT_STEP_MS),
    },
  };
}

// --- leases -----------------------------------------------------------------------------------------

interface Lease {
  readonly holder: string;
  readonly pid: number;
  /** Minutes before now that it ended. */
  readonly endedAgo: number;
  readonly minutes: number;
  readonly end: 'returned' | 'taken_back' | 'holder_gone' | 'expired';
  readonly restoreMs: number | null;
}

/** Four leases that ended, newest first: one this session's day, three before it, one of each ending. */
const LEASES: readonly Lease[] = [
  { holder: 'ComfyUI', pid: 48211, endedAgo: 95, minutes: 10, end: 'returned', restoreMs: 1900 },
  { holder: 'Blender', pid: 31877, endedAgo: 19 * 60, minutes: 75, end: 'expired', restoreMs: 2300 },
  { holder: 'ComfyUI', pid: 27410, endedAgo: 26 * 60, minutes: 28, end: 'taken_back', restoreMs: 1700 },
  { holder: 'Blender', pid: 19002, endedAgo: 50 * 60, minutes: 3, end: 'holder_gone', restoreMs: null },
];

function leaseHistory(now: number): LeaseHistory {
  return LeaseHistorySchema.parse({
    leases: LEASES.map((lease, index) => {
      const ended = now - lease.endedAgo * MINUTE;
      return {
        id: `fixture-lease-${String(index + 1)}`,
        holder: lease.holder,
        pid: lease.pid,
        started_ms: ended - lease.minutes * MINUTE,
        ended_ms: ended,
        end: lease.end,
        restore_ms: lease.restoreMs,
      };
    }),
  });
}

// --- counters ---------------------------------------------------------------------------------------

function gatewayCounters(): GatewayCounters {
  return GatewayCountersSchema.parse({
    connections: 3,
    rejected: {
      reasons: [
        { reason: 'switch_dwell', count: 2 },
        { reason: 'gpu_lease_active', count: 3 },
      ],
    },
    switches: 7,
    wakeups: 1,
    largest_request_bytes: 4_299_161,
    roles: [
      { role: 'worker', count: 3 },
      { role: 'orchestrator', count: 1 },
      { role: 'approval', count: 5 },
    ],
  });
}

// --- the log ----------------------------------------------------------------------------------------

/** A line appears this often; a read after the last id it has gets the lines since. */
const LOG_EVERY_MS = 1500;
/** How many lines exist before the page opens. */
const LOG_HEAD_START = 400;

interface Template {
  readonly level: 'info' | 'warn' | 'error';
  readonly source: string;
  readonly message: string;
}

const LOG_TEMPLATES: readonly Template[] = [
  { level: 'info', source: 'gateway', message: 'POST /v1/chat/completions model=worker → :18081 200 in 2.41 s (412 tok)' },
  { level: 'info', source: 'llama.cpp', message: 'slot 1: prompt 1 184 tok in 0.42 s (2 819 t/s) · decode 412 tok in 3.39 s (121.5 t/s)' },
  { level: 'info', source: 'sidecar', message: 'POST /v1/chat/completions model=approval 200 in 0.88 s (engine reports no timings)' },
  { level: 'info', source: 'gateway', message: 'in_flight=2 queued=0 conns=3' },
  { level: 'info', source: 'daemon', message: 'ready generation=41 port=18081 load=34.1s restore=1.9s tokens=18432' },
  { level: 'info', source: 'daemon', message: 'pre_start_hook name=voice-assistant reason=resume status=200 in 140 ms' },
  { level: 'info', source: 'daemon', message: 'lease released holder=ComfyUI pid=48211 early=true held=10m02s' },
];
const WARNING: Template = { level: 'warn', source: 'gateway', message: '503 switch_dwell model=swarm retry_after=18 (ready 12 s ago, dwell 30 s)' };
const FAILURE: Template = {
  level: 'error',
  source: 'installer',
  message: 'ninfer gsq-rco 0.7.0-gsq: nvcc not found (CUDA toolkit 13.0 required), install aborted, nothing changed',
};

function templateOf(id: number): Template {
  if (id % 113 === 0) return FAILURE;
  if (id % 29 === 0) return WARNING;
  return LOG_TEMPLATES[id % LOG_TEMPLATES.length] ?? WARNING;
}

function logTail(origin: number, now: number, afterId: number | null, limit: number): LogTail {
  const newest = Math.floor((now - origin) / LOG_EVERY_MS) + LOG_HEAD_START;
  const first = Math.max(afterId === null ? 1 : afterId + 1, newest - limit + 1);
  const lines = [];
  for (let id = first; id <= newest; id += 1) {
    const template = templateOf(id);
    lines.push({
      id,
      t_ms: origin + (id - LOG_HEAD_START) * LOG_EVERY_MS,
      level: template.level,
      source: template.source,
      message: template.message,
    });
  }
  return LogTailSchema.parse({ lines });
}

// --- a day of samples ---------------------------------------------------------------------------------

/** 24 h at 720 samples: one every two minutes. */
const DAY_INTERVAL_MS = 120_000;
const DAY_SAMPLES = 720;
/** What another program's work on the card draws while the model is away. */
const BORROWED_W = 330;

interface Away {
  readonly fromMs: number;
  readonly toMs: number;
}

function awayOf(now: number, leaseSince: number | null): readonly Away[] {
  const ended = LEASES.map((lease): Away => {
    const toMs = now - lease.endedAgo * MINUTE;
    return { fromMs: toMs - lease.minutes * MINUTE, toMs };
  });
  return leaseSince === null ? ended : [...ended, { fromMs: leaseSince, toMs: now + HOUR }];
}

/**
 * A day of samples with a hole where each lease was: the model was not there, so the daemon wrote
 * nothing. The energy counter is the card's, so it keeps rising while the card is lent.
 */
function longHistory(now: number, leaseSince: number | null): TelemetryHistory {
  const away = awayOf(now, leaseSince);
  const samples: TelemetryHistory['samples'][number][] = [];
  let energy = 0;
  for (let index = 0; index < DAY_SAMPLES; index += 1) {
    const t = now - (DAY_SAMPLES - 1 - index) * DAY_INTERVAL_MS;
    const lent = away.some((span) => t > span.fromMs && t < span.toMs);
    const idle = index % 150 >= 128;
    const decode = 108 + 16 * Math.sin(index / 17) + 7 * Math.sin(index / 5.3);
    const power = lent ? BORROWED_W : idle ? 30 : 285 + 190 * Math.sin(index / 11) * Math.sin(index / 23) + 22 * Math.sin(index / 2.9);
    energy += Math.round(power * DAY_INTERVAL_MS);
    if (lent) continue;
    samples.push({
      t_ms: t,
      prompt_tps: idle ? 0 : index % 6 === 0 ? 2800 : 0,
      decode_tps: idle ? 0 : Math.round(decode * 10) / 10,
      prompt_s: null,
      decode_s: null,
      gpu_util: idle ? 0 : 80,
      power_w: Math.round(power * 10) / 10,
      energy_mj: energy,
      generated: null,
    });
  }
  return { interval_ms: DAY_INTERVAL_MS, generation: 3, samples };
}

// --- an hour of noisy speed --------------------------------------------------------------------------

/** A 5 s grid over one hour. */
const HOUR_SAMPLES = 720;
const HOUR_INTERVAL_MS = 5000;

/** The same numbers on every machine that takes a screenshot: a fixed seed, not the clock. */
function seeded(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * An hour of decode speed like the one the owner screenshotted: bursts of generation at 60–230
 * tok/s, each request's speed noisy sample to sample, quiet minutes between the bursts, and a
 * peak of 227.5. An idle stretch of 15 s and longer leaves `decode_tps: 0`, which the grid draws
 * as a gap; the hour is laid so that the zoom, the trend and its breaks over idle are all visible
 * inside it. Deterministic (fixed seed) so screenshots repeat.
 */
export function noisyHourHistory(now: number, leaseSince: number | null): TelemetryHistory {
  const random = seeded(20261104);
  const away = awayOf(now, leaseSince);
  const samples: TelemetryHistory['samples'][number][] = [];
  let energy = 0;
  // One pass builds alternating bursts and quiet stretches.
  let mode: 'burst' | 'idle' | 'gap' = 'gap';
  let left = 6;
  let speed = 150;
  for (let index = 0; index < HOUR_SAMPLES; index += 1) {
    const t = now - (HOUR_SAMPLES - 1 - index) * HOUR_INTERVAL_MS;
    if (left <= 0) {
      if (mode === 'burst') {
        // A short silence between requests, and now and then minutes of nothing at all.
        mode = random() < 0.25 ? 'idle' : 'gap';
        left = mode === 'idle' ? Math.floor(24 + random() * 50) : Math.floor(180 + random() * 300);
      } else {
        mode = 'burst';
        left = Math.floor(40 + random() * 140);
        speed = 95 + random() * 115;
      }
    }
    left -= 1;
    const lent = away.some((span) => t > span.fromMs && t < span.toMs);
    const working = mode === 'burst' && !lent;
    if (working) {
      // The speed of a request wobbles sample to sample; a slow drift rides under it.
      speed = Math.max(40, Math.min(226.9, speed + (random() - 0.5) * 46 + Math.sin(index / 37) * 6));
      const decode = Math.round(speed * 10) / 10;
      const power = 250 + decode * 0.9;
      energy += Math.round(power * HOUR_INTERVAL_MS);
      samples.push({
        t_ms: t,
        prompt_tps: index % 46 < 3 ? 2400 + Math.round(random() * 800) : 0,
        decode_tps: decode,
        prompt_s: null,
        decode_s: null,
        gpu_util: 78 + Math.round(random() * 17),
        power_w: Math.round(power * 10) / 10,
        energy_mj: energy,
        generated: null,
      });
    } else if (!lent) {
      const idlePower = mode === 'idle' ? 178 : 96;
      energy += Math.round(idlePower * HOUR_INTERVAL_MS);
      samples.push({
        t_ms: t,
        prompt_tps: 0,
        decode_tps: 0,
        prompt_s: null,
        decode_s: null,
        gpu_util: mode === 'idle' ? 8 : 0,
        power_w: idlePower,
        energy_mj: energy,
        generated: null,
      });
    }
  }
  // The owner's chart peaked at 227.5: make the hour's fastest sample exactly that.
  let peak: (typeof samples)[number] | null = null;
  for (const sample of samples) {
    if (peak === null || (sample.decode_tps ?? 0) > (peak.decode_tps ?? 0)) peak = sample;
  }
  if (peak !== null) peak.decode_tps = 227.5;
  return { interval_ms: HOUR_INTERVAL_MS, generation: 3, samples };
}

// --- the slice ----------------------------------------------------------------------------------------

/** The Activity reads of the fixture daemon, or `undefined` for a daemon that has none (`?activity=off`). */
export function activityFixture(host: ActivityHost, options: ActivityOptions): ActivityApi | undefined {
  if (options.activity === 'off') return undefined;
  const origin = host.now();
  return {
    leases: () => Promise.resolve(leaseHistory(host.now())),
    counters: () => Promise.resolve(gatewayCounters()),
    ...(options.logs === 'on'
      ? { logTail: (afterId: number | null, limit: number) => Promise.resolve(logTail(origin, host.now(), afterId, limit)) }
      : {}),
    ...(options.history === 'day' ? { longHistory: () => Promise.resolve(longHistory(host.now(), host.leaseSinceMs())) } : {}),
  };
}
