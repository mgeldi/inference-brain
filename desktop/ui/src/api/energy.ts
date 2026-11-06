// What the window reads of the daemon's energy ledger: the energy of the CPU package and the GPU
// board over any range (`GET /energy/history`), the price timeline's current step and the ledger's
// state (the dashboard's `energy` component), and the already-priced figures of a model (the
// `electricity_rate` of its row) and of the running launch (`energy_cost_since_load`).
//
// The daemon owns the arithmetic: it records the energy once a second while it runs, keeps it in
// tiers, prices every bucket at the price that applied then and serves the totals. The window only
// picks fields and formats them, so a number on screen is a field of these documents. A figure
// nobody measured is `null` (a part with no sensor, a bucket nothing was recorded in) and never 0;
// a cost is `null` while no price is set. The shell answers the one read with `energy_history`
// (`src/desktop/energy.rs`, the Rust twin of these schemas); `golden.test.ts` parses the daemon's
// goldens (`tests/fixtures/protocol/energy-*.json`) with them. The readers are tolerant like
// `schemas.ts` and repeat its private helpers: a missing key reads as its default, a key this build
// does not know is ignored, a word this build does not know reads as `unknown`.
import { z } from 'zod';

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

/** A closed set of words: any other word is `unknown`. */
function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

/** A closed set of words that may be absent: `null` stays `null`, any other word is `unknown`. */
function maybeWord<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' | null => (value === null || value === undefined ? null : (words.find((candidate) => candidate === value) ?? 'unknown')));
}

/** A nested document whose every key has a default: absent and `null` read as the empty document. */
function section<T extends z.ZodType>(schema: T) {
  return z.preprocess((value) => value ?? {}, schema);
}

const str = z.string();
const num = z.number();

// --- words ---------------------------------------------------------------------------------------

/** The widths of a bucket (`protocol::energy::Step`). */
export const ENERGY_STEPS = ['10s', '1m', '5m', '1h', '1d', '1mo'] as const;
/** Where the CPU package's energy comes from: the RAPL counter, or the hwmon driver's power summed each second. */
export const CPU_SOURCES = ['rapl', 'hwmon'] as const;
/** How the GPU board's energy is known: the driver's counter, or its power times the time. */
export const GPU_SOURCES = ['counter', 'power'] as const;
/** Who had the machine: a model, no model, or the GPU lent to other apps. */
export const OWNER_KINDS = ['model', 'none', 'lent'] as const;
/** Whether the ledger can keep what it records. */
export const PERSISTENCE_STATES = ['writable', 'memory_only', 'locked', 'failed'] as const;
/** Which readings a per-model rate rests on. */
export const RATE_BASES = ['cpu_and_gpu', 'gpu'] as const;

// --- the range -----------------------------------------------------------------------------------

export const EnergySourcesSchema = section(
  z.object({
    cpu: maybeWord(CPU_SOURCES),
    gpu: maybeWord(GPU_SOURCES),
  }),
);

/** The figures of a range or of one bucket: energy, cost and power, per part, and the time each part was measured. */
const FiguresShape = {
  cpu_wh: maybe(num),
  gpu_wh: maybe(num),
  total_wh: maybe(num),
  cpu_cost: maybe(num),
  gpu_cost: maybe(num),
  total_cost: maybe(num),
  cpu_mean_w: maybe(num),
  gpu_mean_w: maybe(num),
  total_mean_w: maybe(num),
  cpu_peak_w: maybe(num),
  gpu_peak_w: maybe(num),
  total_peak_w: maybe(num),
  recorded_s: count,
  cpu_s: count,
  gpu_s: count,
};

export const EnergyBucketSchema = z.object({ start_ms: count, end_ms: count, ...FiguresShape });
export const EnergyTotalsSchema = z.object({ ...FiguresShape, span_s: count });

export const EnergyOwnerSchema = z.object({
  kind: word(OWNER_KINDS),
  model: maybe(str),
  name: maybe(str),
  cpu_wh: maybe(num),
  gpu_wh: maybe(num),
  total_wh: maybe(num),
  total_cost: maybe(num),
  recorded_s: count,
});

export const PriceStepSchema = z.object({ from_ms: count, per_kwh: count });

/** `GET /energy/history`. */
export const EnergyHistorySchema = z.object({
  from_ms: count,
  to_ms: count,
  /** The step served, which is coarser than the one asked for when the data is. */
  step: word(ENERGY_STEPS),
  now_ms: count,
  sources: EnergySourcesSchema,
  /** `null` without a tariff; then every cost is `null` and `prices` is empty. */
  currency: maybe(str),
  prices: list(PriceStepSchema),
  totals: section(EnergyTotalsSchema),
  buckets: list(EnergyBucketSchema),
  owners: list(EnergyOwnerSchema),
});

/** `GET /energy/tariff` and the body of a `POST`'s answer. */
export const TariffViewSchema = z.object({
  currency: maybe(str),
  steps: list(PriceStepSchema),
  current: maybe(z.object({ per_kwh: count, since_ms: count })),
  revision: count,
  applied: flag,
});

// --- the dashboard's component and the priced figures --------------------------------------------

/** The `energy` component of the dashboard: the price in force now, the sensors, and whether the history can be kept. */
export const EnergyStateSchema = z.object({
  tariff: maybe(z.object({ per_kwh: count, currency: text, since_ms: count })),
  sources: EnergySourcesSchema,
  persistence: section(
    z.object({
      status: word(PERSISTENCE_STATES),
      error: maybe(z.object({ code: text, message: text })),
    }),
  ),
  /** The oldest bucket the ledger holds; `null` before the first. */
  recorded_since_ms: maybe(num),
});

/**
 * The energy of a million answer tokens of a model, with the price applied when there is one
 * (`performance_history.electricity_rate` of a model row, and `telemetry.electricity_rate`). The
 * cost and the currency are absent without a tariff, and so is `measured_pct` at full coverage.
 */
export const ElectricityRateSchema = z.object({
  basis: word(RATE_BASES),
  wh_per_million_output: num,
  cost_per_million_output: maybe(num),
  currency: maybe(str),
  measured_pct: maybe(num),
  approximate: flag,
  requests: count,
  output_tokens: count,
  /** Fewer than 5 measured requests or fewer than 5,000 measured output tokens. */
  few: flag,
});

/** `telemetry.energy_cost_since_load`: what the launch has used so far, at the current price. */
export const SessionCostSchema = z.object({
  total: num,
  gpu: num,
  cpu: maybe(num),
  currency: text,
  basis: word(RATE_BASES),
});

// --- the types and the read ----------------------------------------------------------------------

export type EnergyStep = (typeof ENERGY_STEPS)[number];
export type EnergyHistory = z.output<typeof EnergyHistorySchema>;
export type EnergyBucket = z.output<typeof EnergyBucketSchema>;
export type EnergyTotals = z.output<typeof EnergyTotalsSchema>;
export type EnergyOwner = z.output<typeof EnergyOwnerSchema>;
export type EnergySources = z.output<typeof EnergySourcesSchema>;
export type PriceStep = z.output<typeof PriceStepSchema>;
export type TariffView = z.output<typeof TariffViewSchema>;
export type EnergyState = z.output<typeof EnergyStateSchema>;
export type ElectricityRate = z.output<typeof ElectricityRateSchema>;
export type SessionCost = z.output<typeof SessionCostSchema>;

/** One question to the ledger: the half-open range `[from_ms, to_ms)` and the width of a bucket. */
export interface EnergyQuery {
  readonly from_ms: number;
  readonly to_ms: number;
  readonly step: EnergyStep;
}

/**
 * What the energy screens read beyond the dashboard. Absent on an API whose daemon keeps no ledger
 * (an older build, `?energy=off` in the fixture): the screens then say that, and draw no zero.
 */
export interface EnergyApi {
  /** The energy of one range from the daemon's ledger. */
  history(query: EnergyQuery): Promise<EnergyHistory>;
}
