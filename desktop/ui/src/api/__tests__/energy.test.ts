import { describe, expect, it } from 'vitest';

import { ElectricityRateSchema, EnergyHistorySchema, EnergyStateSchema, SessionCostSchema } from '../energy';
import { EnergyFixture, energyOptions, type EnergyHost, type EnergyMode } from '../fixtureEnergy';
import type { JobSnapshot } from '../types';

// The documents of the energy ledger as the window reads them, and the fixture daemon that stands
// in for the real one in the browser build: its answers have to be the ones the daemon gives
// (sums that add up, a null that is never a zero, a price that is dated), because the specs and the
// screenshots are taken against it.

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const NOW = new Date(2026, 10, 2, 15, 20).getTime();

interface Jobs {
  readonly list: { readonly label: string; readonly status: string; readonly error: string | null }[];
  readonly shown: { count: number };
}

function host(jobs: Jobs): EnergyHost {
  return {
    now: () => NOW,
    model: () => ({ key: 'example-27b', name: 'Example 27B' }),
    refusal: () => null,
    newJob: (label, status, outcome) => {
      jobs.list.push({ label, status, error: outcome?.error ?? null });
      return { id: `job-${String(jobs.list.length)}`, status } as unknown as JobSnapshot;
    },
    show: () => {
      jobs.shown.count += 1;
    },
  };
}

function fixture(query = '', jobs: Jobs = { list: [], shown: { count: 0 } }): EnergyFixture {
  return new EnergyFixture(energyOptions(query), host(jobs));
}

const range = (days: number): { from_ms: number; to_ms: number } => ({ from_ms: NOW - days * DAY, to_ms: NOW });

describe('the readers are tolerant, like the Rust ones', () => {
  it('read a missing key as its default and an unknown word as unknown, never a zero for what is unknown', () => {
    const history = EnergyHistorySchema.parse({ step: '2h', sources: { cpu: 'acpi' }, totals: { total_wh: 5 }, buckets: [{ start_ms: 1 }] });

    expect(history.step).toBe('unknown');
    expect(history.sources).toEqual({ cpu: 'unknown', gpu: null });
    expect(history.currency).toBeNull();
    expect(history.totals.cpu_wh).toBeNull();
    expect(history.totals.total_wh).toBe(5);
    expect(history.buckets[0]).toMatchObject({ start_ms: 1, total_wh: null, recorded_s: 0 });
    expect(history.owners).toEqual([]);
  });

  it('read the state of the ledger and the keys the daemon leaves out', () => {
    const state = EnergyStateSchema.parse({ persistence: { status: 'full' } });

    expect(state.tariff).toBeNull();
    expect(state.persistence).toEqual({ status: 'unknown', error: null });
    expect(state.recorded_since_ms).toBeNull();
    expect(ElectricityRateSchema.parse({ basis: 'gpu', wh_per_million_output: 9 })).toMatchObject({ cost_per_million_output: null, measured_pct: null, few: false });
    expect(SessionCostSchema.parse({ total: 1, gpu: 1, currency: 'EUR', basis: 'gpu' }).cpu).toBeNull();
  });

  it('refuse a value of the wrong type', () => {
    expect(EnergyHistorySchema.safeParse({ totals: { total_wh: 'a lot' } }).success).toBe(false);
  });
});

describe('the fixture ledger', () => {
  it('adds up: the total of a range is its buckets, and the owners are the total', () => {
    const history = fixture().history({ ...range(3), step: '1h' });

    expect(history.buckets.length).toBeGreaterThan(60);
    const sum = (pick: (bucket: (typeof history.buckets)[number]) => number | null): number => history.buckets.reduce((total, bucket) => total + (pick(bucket) ?? 0), 0);
    expect(sum((bucket) => bucket.total_wh)).toBeCloseTo(history.totals.total_wh ?? 0, 1);
    expect(sum((bucket) => bucket.cpu_wh) + sum((bucket) => bucket.gpu_wh)).toBeCloseTo(history.totals.total_wh ?? 0, 1);
    expect(sum((bucket) => bucket.total_cost)).toBeCloseTo(history.totals.total_cost ?? 0, 3);
    const owned = history.owners.reduce((total, owner) => total + (owner.total_wh ?? 0), 0);
    expect(owned).toBeCloseTo(history.totals.total_wh ?? 0, 1);
    expect(history.owners.map((owner) => owner.total_wh)).toEqual([...history.owners.map((owner) => owner.total_wh)].sort((a, b) => (b ?? 0) - (a ?? 0)));
    expect(history.totals.cpu_peak_w).toBeGreaterThan(0);
    expect(history.totals.total_peak_w ?? 0).toBeGreaterThanOrEqual(history.totals.gpu_peak_w ?? 0);
  });

  it('names its owners: the loaded model with its name, no model, and the lent GPU, over a month', () => {
    const history = fixture().history({ ...range(30), step: '1d' });

    expect(history.owners.find((owner) => owner.kind === 'model')).toMatchObject({ model: 'example-27b', name: 'Example 27B' });
    expect(history.owners.map((owner) => owner.kind)).toEqual(expect.arrayContaining(['model', 'none', 'lent']));
    expect(history.owners.filter((owner) => owner.kind !== 'model').every((owner) => owner.model === null && owner.name === null)).toBe(true);
  });

  it('reaches 45 days back, answers a range before that with nothing measured, and omits buckets that have not begun', () => {
    const early = fixture().history({ from_ms: NOW - 60 * DAY, to_ms: NOW - 50 * DAY, step: '1d' });
    expect(early.totals.recorded_s).toBe(0);
    expect(early.totals.total_wh).toBeNull();
    expect(early.buckets.every((bucket) => bucket.total_wh === null)).toBe(true);

    const future = fixture().history({ from_ms: NOW - HOUR, to_ms: NOW + 30 * DAY, step: '1d' });
    expect(future.buckets.at(-1)?.start_ms).toBeLessThan(NOW);
    expect(future.totals.span_s).toBeLessThanOrEqual(DAY / 1000);
  });

  it('coarsens a step the data does not have: ten seconds beyond two hours, minutes beyond 35 days', () => {
    expect(fixture().history({ from_ms: NOW - 3 * HOUR, to_ms: NOW, step: '10s' }).step).toBe('1m');
    expect(fixture().history({ from_ms: NOW - 20 * 60_000, to_ms: NOW, step: '10s' }).step).toBe('10s');
    expect(fixture().history({ from_ms: NOW - 40 * DAY, to_ms: NOW - 38 * DAY, step: '5m' }).step).toBe('1h');
  });

  it('refuses a range with more than 2000 buckets', () => {
    expect(() => fixture().history({ from_ms: NOW - 40 * DAY, to_ms: NOW, step: '10s' })).toThrow('too_many_buckets');
  });

  it('records nothing for the hours the background service did not run (?energy=gaps), and a null is never a zero', () => {
    const history = fixture('?energy=gaps').history({ from_ms: new Date(2026, 10, 1).getTime(), to_ms: new Date(2026, 10, 2).getTime(), step: '1h' });

    const night = history.buckets.filter((bucket) => [2, 3, 4].includes(new Date(bucket.start_ms).getHours()));
    expect(night).toHaveLength(3);
    for (const bucket of night) {
      expect(bucket).toMatchObject({ recorded_s: 0, cpu_wh: null, gpu_wh: null, total_wh: null, total_cost: null, total_mean_w: null });
    }
    expect(history.totals.recorded_s).toBeLessThan(history.totals.span_s);
    expect(history.totals.recorded_s).toBe(21 * 3600);
  });

  it('has no CPU for a PC that does not report it, so the total is the GPU alone, and nothing at all for one that reports neither', () => {
    const nocpu = fixture('?energy=nocpu').history({ ...range(1), step: '1h' });
    expect(nocpu.sources).toEqual({ cpu: null, gpu: 'counter' });
    expect(nocpu.totals.cpu_wh).toBeNull();
    expect(nocpu.totals.cpu_s).toBe(0);
    expect(nocpu.totals.total_wh).toBe(nocpu.totals.gpu_wh);
    expect(nocpu.totals.total_peak_w).toBe(nocpu.totals.gpu_peak_w);

    const none = fixture('?energy=none');
    expect(none.component()).toMatchObject({ sources: { cpu: null, gpu: null }, recorded_since_ms: null });
    expect(none.history({ ...range(1), step: '1h' }).totals).toMatchObject({ total_wh: null, recorded_s: 0 });
  });

  it('says how the GPU is known, and that a locked ledger keeps only today', () => {
    expect(fixture('?energy=power').component()?.sources.gpu).toBe('power');
    const locked = fixture('?energy=locked').component();
    expect(locked?.persistence).toMatchObject({ status: 'locked', error: { code: 'energy_locked' } });
    expect(locked?.recorded_since_ms).toBe(new Date(2026, 10, 2).getTime());
  });

  it('is absent for a daemon that has no ledger, and its reads are refused as the route is', async () => {
    const off = fixture('?energy=off');

    expect(off.present).toBe(false);
    expect(off.component()).toBeNull();
    expect(fixture('?energy=failing').component()).not.toBeNull();
    await expect(fixture('?energy=failing').slice().history({ from_ms: 0, to_ms: 1, step: '1h' })).rejects.toThrow('did not answer');
    await expect(off.slice().history({ from_ms: 0, to_ms: 1, step: '1h' })).rejects.toThrow('does not know this route');
    expect(off.rate('aster-35b-a3b')).toBeNull();
  });

  it('reads every option and falls back to the default for a word it does not know', () => {
    const modes: EnergyMode[] = ['on', 'off', 'failing', 'nocpu', 'nogpu', 'power', 'none', 'gaps', 'locked'];

    for (const mode of modes) expect(energyOptions(`?energy=${mode}`).energy).toBe(mode);
    expect(energyOptions('?energy=sideways')).toEqual({ energy: 'on', price: 'set' });
    expect(energyOptions('?price=none').price).toBe('none');
  });
});

describe('the fixture tariff', () => {
  it('starts at 0.32 EUR since twelve days, with the price before it priced into the older buckets', () => {
    const ledger = fixture();
    const history = ledger.history({ ...range(30), step: '1d' });

    expect(ledger.component()?.tariff).toMatchObject({ per_kwh: 0.32, currency: 'EUR' });
    expect(history.prices.map((price) => price.per_kwh)).toEqual([0.3, 0.32]);
    const [old, recent] = [history.buckets[2], history.buckets.at(-3)];
    expect((old?.total_cost ?? 0) / ((old?.total_wh ?? 1) / 1000)).toBeCloseTo(0.3, 2);
    expect((recent?.total_cost ?? 0) / ((recent?.total_wh ?? 1) / 1000)).toBeCloseTo(0.32, 2);
  });

  it('starts without a price for ?price=none: every cost is null, the energy stays', () => {
    const ledger = fixture('?price=none');
    const history = ledger.history({ ...range(1), step: '1h' });

    expect(ledger.component()?.tariff).toBeNull();
    expect(history.currency).toBeNull();
    expect(history.prices).toEqual([]);
    expect(history.totals.total_cost).toBeNull();
    expect(history.totals.total_wh).toBeGreaterThan(0);
    expect(ledger.rate('aster-35b-a3b')).toMatchObject({ cost_per_million_output: null, currency: null });
  });

  it('applies the rules of the daemon: a first price covers the whole history, a later one holds from now on, a new currency needs the whole history', () => {
    const jobs: Jobs = { list: [], shown: { count: 0 } };
    const ledger = fixture('?price=none', jobs);
    const set = (per_kwh: number, currency: string, applies: 'from_now' | 'whole_history') => ledger.play({ action: 'control', command: { action: 'set_tariff', per_kwh, currency, applies } });

    set(0.3, 'EUR', 'from_now');
    expect(ledger.history({ ...range(1), step: '1h' }).prices).toEqual([{ from_ms: 0, per_kwh: 0.3 }]);
    set(0.35, 'EUR', 'from_now');
    expect(ledger.component()?.tariff).toEqual({ per_kwh: 0.35, currency: 'EUR', since_ms: NOW });
    set(0.35, 'EUR', 'from_now');
    expect(ledger.history({ ...range(1), step: '1h' }).prices).toHaveLength(2);
    set(0.4, 'usd', 'from_now');
    expect(jobs.list.at(-1)).toMatchObject({ status: 'failed', error: 'a new currency applies to the whole history' });
    set(0.4, 'usd', 'whole_history');
    expect(ledger.component()?.tariff).toEqual({ per_kwh: 0.4, currency: 'USD', since_ms: 0 });
    expect(jobs.shown.count).toBe(4);
  });

  it('removes every price on clear, and refuses what is not a price in the daemon\'s words', () => {
    const jobs: Jobs = { list: [], shown: { count: 0 } };
    const ledger = fixture('', jobs);

    ledger.play({ action: 'control', command: { action: 'set_tariff', per_kwh: -1, currency: 'EUR', applies: 'from_now' } });
    ledger.play({ action: 'control', command: { action: 'set_tariff', per_kwh: 0.3, currency: 'EU', applies: 'from_now' } });
    expect(jobs.list.map((job) => job.error)).toEqual(['the price of a kilowatt hour cannot be negative', 'a currency is a code of three letters']);
    expect(ledger.component()?.tariff).not.toBeNull();

    ledger.play({ action: 'control', command: { action: 'clear_tariff' } });
    expect(ledger.component()?.tariff).toBeNull();
    expect(ledger.play({ action: 'refresh' })).toBeNull();
  });

  it('gives three models a rate, priced at the current price, and the rest none', () => {
    const ledger = fixture();

    expect(ledger.rate('aster-35b-a3b')).toMatchObject({ basis: 'cpu_and_gpu', measured_pct: 94, cost_per_million_output: 0.42, currency: 'EUR', few: false });
    expect(ledger.rate('borealis-27b')).toMatchObject({ basis: 'gpu', approximate: true });
    expect(ledger.rate('gale-code-24b')?.few).toBe(true);
    expect(ledger.rate('cinder-27b-awq')).toBeNull();
  });
});
