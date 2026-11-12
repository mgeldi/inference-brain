// The energy ledger of the fixture build: a synthetic, deterministic record of the CPU package and
// the GPU board for the last 45 days, built from the present for any query, the electricity tariff
// the daemon keeps (a price timeline that `set_tariff` and `clear_tariff` change, so the costs
// move), and a per-model rate for three models of the ready scenario. Fixture-only: nothing here is
// in the production bundle, and the arithmetic is the fixture's own (the real daemon does it; the
// window never does).
//
// Options (read from the page's query string, apart from `FixtureOptions` so that these screens add
// nothing to the shared parser):
//   ?energy=on        the ledger of a PC that reports the CPU and the GPU (the default)
//   ?energy=off       a daemon without a ledger (older than the route): no `energy` component, and a read
//                     is refused as the route's 404 is, as the shell answers it
//   ?energy=failing   a daemon with a ledger whose reads fail (a daemon that is restarting, a timeout)
//   ?energy=nocpu     a PC that does not report the CPU's power (the total is the GPU alone)
//   ?energy=nogpu     a PC that does not report the GPU's power
//   ?energy=power     a GPU whose energy is worked out from power readings
//   ?energy=none      a PC that reports neither: nothing is recorded
//   ?energy=gaps      the background service did not run from 02:00 to 05:00 on any day
//   ?energy=locked    another daemon holds the history: only today is kept, in memory
//   ?price=none       no electricity price is set yet (the default is a price of 0.32 since 12 days)
import { IbError } from './api';
import type { ElectricityRate, EnergyApi, EnergyBucket, EnergyHistory, EnergyOwner, EnergyQuery, EnergyState, EnergyStep, PriceStep } from './energy';
import type { ControlAction, Dashboard, JobId, JobSnapshot, ProductAction } from './types';

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** How far back the fixture's ledger reaches. */
const RECORDED_DAYS = 45;
/** The longest a range may have buckets for (the daemon's limit). */
const MAX_BUCKETS = 2000;
/** The fine tier of the daemon: a 10 s step is served only this far back. */
const FINE_MS = 2 * HOUR;
/** The minute tier: beyond it the daemon serves hours. */
const MINUTE_TIER_MS = 35 * DAY;

export const ENERGY_MODES = ['on', 'off', 'failing', 'nocpu', 'nogpu', 'power', 'none', 'gaps', 'locked'] as const;
export type EnergyMode = (typeof ENERGY_MODES)[number];

export interface EnergyOptions {
  readonly energy: EnergyMode;
  readonly price: 'set' | 'none';
}

/** The options of a query string; a missing or unknown value is the default. */
export function energyOptions(search: string): EnergyOptions {
  const query = new URLSearchParams(search);
  // The CPU meter reads sysfs: the `windows` scenario's PC records the GPU alone.
  const mode = ENERGY_MODES.find((candidate) => candidate === query.get('energy')) ?? (query.get('scenario') === 'windows' ? 'nocpu' : 'on');
  return { energy: mode, price: query.get('price') === 'none' ? 'none' : 'set' };
}

/** What the fixture ledger needs to know of the page it is part of. */
export interface EnergyHost {
  now(): number;
  /** The catalog key and display name of the model the ledger attributes the loaded hours to. */
  model(): { readonly key: string; readonly name: string } | null;
  /** The scripted refusal's words (`refuseNext`), once; a scripted rejection throws. */
  refusal(): string | null;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
  /** Shows the dashboard again, with the price the ledger holds now. */
  show(): void;
}

// --- the record ------------------------------------------------------------------------------------

type OwnerKey = 'model' | 'none' | 'lent';

interface Instant {
  readonly owner: OwnerKey;
  readonly cpuW: number;
  readonly gpuW: number;
}

/** The hour of the local day and the day of the year of `t`. */
function clockOf(t: number): { readonly hour: number; readonly day: number } {
  const date = new Date(t);
  const start = new Date(date.getFullYear(), 0, 0).getTime();
  return { hour: date.getHours() + date.getMinutes() / 60, day: Math.floor((t - start) / DAY) };
}

/**
* What the machine drew at `t`: a model loaded around the clock, busy in bursts that come often by
 * day and rarely at night, with no model for the first hours of every fourth morning and the card
 * lent for two afternoon hours every sixth day. Smooth in time, so any step reads it.
 */
function instantAt(t: number): Instant {
  const { hour, day } = clockOf(t);
  const lent = day % 6 === 2 && hour >= 14 && hour < 16;
  const unloaded = (day % 4 === 1 && hour < 9) || (day % 9 === 5 && hour >= 20);
  const load = Math.max(0, Math.min(1, 0.5 + 0.5 * Math.sin(t / 2_300_000) * Math.sin(t / 610_000 + day)));
  const daytime = hour >= 8 && hour < 23;
  const burst = Math.sin(t / 5_400_000 + day * 1.7) > (daytime ? -0.35 : 0.6);
  const busy = burst ? load : 0;
  if (lent) return { owner: 'lent', cpuW: 24 + 6 * load, gpuW: 170 + 110 * load };
  if (!unloaded) return { owner: 'model', cpuW: 28 + 36 * busy + 3 * load, gpuW: 31 + 215 * busy + 6 * load };
  return { owner: 'none', cpuW: 16 + 4 * load, gpuW: 12 + 2 * load };
}

const round = (value: number, digits: number): number => {
  const scale = 10 ** digits;
  return Math.round(value * scale) / scale;
};

interface Part {
  seconds: number;
  wh: number;
  peak: number;
}

interface Sums {
  recorded: number;
  cpu: Part;
  gpu: Part;
  /** The highest sum at one sample where both parts were measured (else the peak of the one part). */
  bothPeak: number;
  cost: { cpu: number; gpu: number };
}

const emptyPart = (): Part => ({ seconds: 0, wh: 0, peak: 0 });
const emptySums = (): Sums => ({ recorded: 0, cpu: emptyPart(), gpu: emptyPart(), bothPeak: 0, cost: { cpu: 0, gpu: 0 } });

/** A figure that is `null` while its part was never measured. */
function figure(part: Part, digits: number, pick: (part: Part) => number): number | null {
  return part.seconds === 0 ? null : round(pick(part), digits);
}

/** The bucket price: the step in force at the bucket's start; the first step before that. */
function priceAt(steps: readonly PriceStep[], startMs: number): number | null {
  if (steps.length === 0) return null;
  let found = steps[0]?.per_kwh ?? null;
  for (const step of steps) if (step.from_ms <= startMs) found = step.per_kwh;
  return found;
}

// --- the calendar ----------------------------------------------------------------------------------

const FIXED_MS: Readonly<Partial<Record<EnergyStep, number>>> = { '10s': 10 * SECOND, '1m': MINUTE, '5m': 5 * MINUTE };

/** The start of the bucket `t` falls in, on the local clock for hours, days and months. */
function floorTo(step: EnergyStep, t: number): number {
  const fixed = FIXED_MS[step];
  if (fixed !== undefined) return Math.floor(t / fixed) * fixed;
  const date = new Date(t);
  if (step === '1h') return new Date(date.getFullYear(), date.getMonth(), date.getDate(), date.getHours()).getTime();
  if (step === '1d') return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  return new Date(date.getFullYear(), date.getMonth(), 1).getTime();
}

/** The start of the bucket after the one that starts at `start`. */
function nextOf(step: EnergyStep, start: number): number {
  const fixed = FIXED_MS[step];
  if (fixed !== undefined) return start + fixed;
  // An hour is an hour on the epoch: the hour that is repeated when the clocks go back is two buckets.
  if (step === '1h') return start + HOUR;
  const date = new Date(start);
  if (step === '1d') return new Date(date.getFullYear(), date.getMonth(), date.getDate() + 1).getTime();
  return new Date(date.getFullYear(), date.getMonth() + 1, 1).getTime();
}

/** The step the daemon serves for a range this old: the finest the data has over the whole range. */
function servedStep(step: EnergyStep, fromMs: number, nowMs: number): EnergyStep {
  if (step === '10s' && fromMs < nowMs - FINE_MS) return '1m';
  if ((step === '1m' || step === '5m') && fromMs < nowMs - MINUTE_TIER_MS) return '1h';
  return step;
}

// --- the ledger ------------------------------------------------------------------------------------

const MODEL_RATES: Readonly<Record<string, Omit<ElectricityRate, 'cost_per_million_output' | 'currency'>>> = {
  'aster-35b-a3b': { basis: 'cpu_and_gpu', wh_per_million_output: 1312.5, measured_pct: 94, approximate: false, requests: 41, output_tokens: 182_340, few: false },
  'borealis-27b': { basis: 'gpu', wh_per_million_output: 940, measured_pct: 62, approximate: true, requests: 17, output_tokens: 61_200, few: false },
  'gale-code-24b': { basis: 'cpu_and_gpu', wh_per_million_output: 1580.4, measured_pct: null, approximate: false, requests: 3, output_tokens: 2_100, few: true },
};

export class EnergyFixture {
  private steps: PriceStep[];
  private currency: string | null;
  private revision = 1;

  constructor(
    private readonly options: EnergyOptions,
    private readonly host: EnergyHost,
  ) {
    const now = host.now();
    const since = floorTo('1d', now - 12 * DAY);
    this.steps = options.price === 'set' ? [{ from_ms: 0, per_kwh: 0.3 }, { from_ms: since, per_kwh: 0.32 }] : [];
    this.currency = options.price === 'set' ? 'EUR' : null;
  }

  /** Whether this daemon has a ledger at all. */
  get present(): boolean {
    return this.options.energy !== 'off';
  }

  private get hasCpu(): boolean {
    return this.options.energy !== 'nocpu' && this.options.energy !== 'none';
  }

  private get hasGpu(): boolean {
    return this.options.energy !== 'nogpu' && this.options.energy !== 'none';
  }

  /** The first moment the ledger holds; `null` when it records nothing. */
  private recordedSince(): number | null {
    if (!this.hasCpu && !this.hasGpu) return null;
    const now = this.host.now();
    if (this.options.energy === 'locked') return floorTo('1d', now);
    return Math.floor((now - RECORDED_DAYS * DAY) / HOUR) * HOUR;
  }

  /** Whether the background service ran at `t` (the `gaps` option stops it for three hours a night). */
  private ran(t: number): boolean {
    if (this.options.energy !== 'gaps') return true;
    const hour = new Date(t).getHours();
    return hour < 2 || hour >= 5;
  }

  // --- the dashboard's component and the rows ---

  /** The `energy` component of the dashboard, or `null` for a daemon without a ledger. */
  component(): EnergyState | null {
    if (!this.present) return null;
    const last = this.steps.at(-1);
    const locked = this.options.energy === 'locked';
    return {
      tariff: last === undefined || this.currency === null ? null : { per_kwh: last.per_kwh, currency: this.currency, since_ms: last.from_ms },
      sources: { cpu: this.hasCpu ? 'hwmon' : null, gpu: this.hasGpu ? (this.options.energy === 'power' ? 'power' : 'counter') : null },
      persistence: locked
        ? { status: 'locked', error: { code: 'energy_locked', message: 'Another background service holds the energy history.' } }
        : { status: 'writable', error: null },
      recorded_since_ms: this.recordedSince(),
    };
  }

  /** The per-model rate of `key`, priced at the current price; `null` for a model that has not answered while measured. */
  rate(key: string): ElectricityRate | null {
    const base = MODEL_RATES[key];
    if (!this.present || base === undefined) return null;
    const last = this.steps.at(-1);
    const priced = last === undefined || this.currency === null;
    return {
      ...base,
      cost_per_million_output: priced ? null : round((base.wh_per_million_output / 1000) * last.per_kwh, 4),
      currency: priced ? null : this.currency,
    };
  }

  /** `dashboard` with the ledger's component and the models' rates put in, or without them for a daemon that has none. */
  decorate(dashboard: Dashboard): Dashboard {
    const component = this.component();
    if (component === null) return { ...dashboard, energy: null };
    const models = {
      ...dashboard.models,
      models: dashboard.models.models.map((row) => {
        const rate = this.rate(row.key);
        const history = row.performance_history;
        return history === null ? row : { ...row, performance_history: { ...history, electricity_rate: rate } };
      }),
    };
    return { ...dashboard, energy: component, models };
  }

  // --- the read ---

  /**
   * The `energy` slice of the API. The shell's API always has it, whatever the daemon behind it is:
   * for a daemon that has no ledger, or whose reads fail, a read is refused.
   */
  slice(): EnergyApi {
    return {
      history: (query) =>
        new Promise((resolve, reject) => {
          if (!this.present) reject(new IbError('refused', 'The daemon does not know this route.'));
          else if (this.options.energy === 'failing') reject(new IbError('gone', 'The daemon did not answer.'));
          else resolve(this.history(query));
        }),
    };
  }

  private bucketSums(start: number, end: number, nowMs: number, owners: Map<OwnerKey, Sums>, spacing: number): Sums {
    const since = this.recordedSince();
    const sums = emptySums();
    const price = priceAt(this.steps, start);
    const last = Math.min(end, nowMs);
    for (let from = start; from < last; from += spacing) {
      const to = Math.min(from + spacing, last);
      const at = (from + to) / 2;
      if (since === null || at < since || !this.ran(at)) continue;
      const sample = instantAt(at);
      const owner = owners.get(sample.owner) ?? emptySums();
      owners.set(sample.owner, owner);
      for (const target of [sums, owner]) this.add(target, sample, (to - from) / SECOND, price);
    }
    return sums;
  }

  private add(target: Sums, sample: Instant, dt: number, price: number | null): void {
    target.recorded += dt;
    const parts: [Part, number, 'cpu' | 'gpu', boolean][] = [
      [target.cpu, sample.cpuW, 'cpu', this.hasCpu],
      [target.gpu, sample.gpuW, 'gpu', this.hasGpu],
    ];
    let both = 0;
    for (const [part, watts, key, measured] of parts) {
      if (!measured) continue;
      part.seconds += dt;
      part.wh += (watts * dt) / 3600;
      part.peak = Math.max(part.peak, watts);
      both += watts;
      if (price !== null) target.cost[key] += ((watts * dt) / 3600 / 1000) * price;
    }
    target.bothPeak = Math.max(target.bothPeak, both);
  }

  private figures(sums: Sums, withCost: boolean): Omit<EnergyBucket, 'start_ms' | 'end_ms'> {
    if (sums.recorded === 0) {
      return { cpu_wh: null, gpu_wh: null, total_wh: null, cpu_cost: null, gpu_cost: null, total_cost: null, cpu_mean_w: null, gpu_mean_w: null, total_mean_w: null, cpu_peak_w: null, gpu_peak_w: null, total_peak_w: null, recorded_s: 0, cpu_s: 0, gpu_s: 0 };
    }
    const { cpu, gpu } = sums;
    const measured = cpu.seconds > 0 || gpu.seconds > 0;
    const mean = (part: Part): number | null => figure(part, 1, (entry) => (entry.wh * 3600) / entry.seconds);
    const cost = (value: number, part: Part): number | null => (withCost && part.seconds > 0 ? round(value, 6) : null);
    const totalMean = cpu.seconds > 0 || gpu.seconds > 0 ? round((mean(cpu) ?? 0) + (mean(gpu) ?? 0), 1) : null;
    return {
      cpu_wh: figure(cpu, 4, (part) => part.wh),
      gpu_wh: figure(gpu, 4, (part) => part.wh),
      total_wh: measured ? round(cpu.wh + gpu.wh, 4) : null,
      cpu_cost: cost(sums.cost.cpu, cpu),
      gpu_cost: cost(sums.cost.gpu, gpu),
      total_cost: withCost && measured ? round(sums.cost.cpu + sums.cost.gpu, 6) : null,
      cpu_mean_w: mean(cpu),
      gpu_mean_w: mean(gpu),
      total_mean_w: totalMean,
      cpu_peak_w: figure(cpu, 1, (part) => part.peak),
      gpu_peak_w: figure(gpu, 1, (part) => part.peak),
      total_peak_w: measured ? round(sums.bothPeak, 1) : null,
      recorded_s: Math.round(sums.recorded),
      cpu_s: Math.round(cpu.seconds),
      gpu_s: Math.round(gpu.seconds),
    };
  }

  /** The range, bucket by bucket, as the daemon's `GET /energy/history` answers it. */
  history(query: EnergyQuery): EnergyHistory {
    const nowMs = this.host.now();
    const step = servedStep(query.step, query.from_ms, nowMs);
    const from = floorTo(step, query.from_ms);
    const withCost = this.steps.length > 0 && this.currency !== null;
    const owners = new Map<OwnerKey, Sums>();
    const total = emptySums();
    const buckets: EnergyBucket[] = [];
    for (let start = from; start < query.to_ms && start < nowMs; start = nextOf(step, start)) {
      if (buckets.length >= MAX_BUCKETS) throw new Error('too_many_buckets');
      const end = nextOf(step, start);
      const spacing = Math.max(10 * SECOND, Math.min((end - start) / 6, 10 * MINUTE));
      const sums = this.bucketSums(start, end, nowMs, owners, spacing);
      buckets.push({ start_ms: start, end_ms: end, ...this.figures(sums, withCost) });
      total.recorded += sums.recorded;
      for (const key of ['cpu', 'gpu'] as const) {
        total[key].seconds += sums[key].seconds;
        total[key].wh += sums[key].wh;
        total[key].peak = Math.max(total[key].peak, sums[key].peak);
        total.cost[key] += sums.cost[key];
      }
      total.bothPeak = Math.max(total.bothPeak, sums.bothPeak);
    }
    const alignedEnd = buckets.length === 0 ? from : (buckets.at(-1)?.end_ms ?? from);
    const last = this.steps.at(-1);
    return {
      from_ms: from,
      to_ms: alignedEnd,
      step,
      now_ms: nowMs,
      sources: this.component()?.sources ?? { cpu: null, gpu: null },
      currency: withCost ? this.currency : null,
      prices: this.steps.filter((entry, index) => entry.from_ms < alignedEnd && (this.steps[index + 1]?.from_ms ?? Infinity) > from),
      totals: { ...this.figures(total, withCost && last !== undefined), span_s: Math.max(0, Math.round((Math.min(alignedEnd, nowMs) - from) / SECOND)) },
      buckets,
      owners: this.ownersOf(owners, withCost),
    };
  }

  private ownersOf(owners: Map<OwnerKey, Sums>, withCost: boolean): EnergyOwner[] {
    const model = this.host.model();
    const rows: EnergyOwner[] = [];
    for (const [kind, sums] of owners) {
      if (sums.recorded === 0) continue;
      const figures = this.figures(sums, withCost);
      rows.push({
        kind,
        model: kind === 'model' ? (model?.key ?? null) : null,
        name: kind === 'model' ? (model?.name ?? model?.key ?? null) : null,
        cpu_wh: figures.cpu_wh,
        gpu_wh: figures.gpu_wh,
        total_wh: figures.total_wh,
        total_cost: figures.total_cost,
        recorded_s: figures.recorded_s,
      });
    }
    return rows.sort((a, b) => (b.total_wh ?? 0) - (a.total_wh ?? 0));
  }

  // --- the tariff ---

  /** The daemon's rules for a new price (`energy::tariff::apply`), with its words for a refusal. */
  private applyTariff(command: Extract<ControlAction, { action: 'set_tariff' }>): string | null {
    const price = command.per_kwh;
    if (!Number.isFinite(price)) return 'the price of a kilowatt hour must be a number';
    if (price < 0) return 'the price of a kilowatt hour cannot be negative';
    if (price > 10) return 'the price of a kilowatt hour cannot be more than 10';
    if (!/^[A-Za-z]{3}$/.test(command.currency)) return 'a currency is a code of three letters';
    const currency = command.currency.toUpperCase();
    const now = this.host.now();
    const first = this.steps.length === 0;
    if (!first && command.if_absent === true) return null;
    if (first || command.applies === 'whole_history') {
      this.steps = [{ from_ms: 0, per_kwh: price }];
    } else if (currency !== this.currency) {
      return 'a new currency applies to the whole history';
    } else {
      const last = this.steps.at(-1);
      if (last?.per_kwh === price) return null;
      this.steps = last !== undefined && now <= last.from_ms ? [...this.steps.slice(0, -1), { from_ms: last.from_ms, per_kwh: price }] : [...this.steps, { from_ms: now, per_kwh: price }];
    }
    this.currency = currency;
    this.revision += 1;
    return null;
  }

  /** The job of `set_tariff` or `clear_tariff`, or `null` when `action` is neither (and nothing is touched). */
  play(action: ProductAction): JobId | null {
    if (action.action !== 'control') return null;
    const { command } = action;
    if (command.action !== 'set_tariff' && command.action !== 'clear_tariff') return null;
    const label = command.action;
    const refused = this.host.refusal();
    if (refused !== null) return this.host.newJob(label, 'failed', { error: refused }).id;
    if (command.action === 'clear_tariff') {
      this.steps = [];
      this.currency = null;
      this.revision += 1;
    } else {
      const error = this.applyTariff(command);
      if (error !== null) return this.host.newJob(label, 'failed', { error }).id;
    }
    this.host.show();
    return this.host.newJob(label, 'succeeded', { result: { applied: true, revision: this.revision } }).id;
  }
}
