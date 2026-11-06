import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import { EnergyHistorySchema, EnergyStateSchema, ElectricityRateSchema, SessionCostSchema, TariffViewSchema } from '../energy';
import { RoleUsageSchema } from '../roleUsage';
import { DashboardSchema, ModelsSchema, StatusSchema, TelemetryHistorySchema } from '../schemas';

// The daemon's own golden files: a Rust DTO change that changes a golden fails this suite, and a
// schema that cannot read what the daemon writes fails here before it fails in a window.
const REPO = resolve(import.meta.dirname, '../../../../..');
const PROTOCOL = resolve(REPO, 'tests/fixtures/protocol');
const TUI = resolve(REPO, 'tests/fixtures/tui');

function json(directory: string, file: string): unknown {
  return JSON.parse(readFileSync(resolve(directory, file), 'utf8')) as unknown;
}

function files(directory: string, prefix: string): string[] {
  return readdirSync(directory)
    .filter((name) => name.startsWith(prefix) && name.endsWith('.json'))
    .sort();
}

describe('the daemon goldens', () => {
  it('protocol goldens parse with the schemas', () => {
    const statuses = files(PROTOCOL, 'status-');
    const models = files(PROTOCOL, 'models-');
    expect(statuses.length).toBeGreaterThanOrEqual(7);
    expect(models.length).toBeGreaterThanOrEqual(3);
    for (const file of statuses) {
      expect(StatusSchema.safeParse(json(PROTOCOL, file)).success, file).toBe(true);
    }
    for (const file of models) {
      expect(ModelsSchema.safeParse(json(PROTOCOL, file)).success, file).toBe(true);
    }
  });

  it('keeps what a golden says, not only that it parses', () => {
    const ready = StatusSchema.parse(json(PROTOCOL, 'status-ready.json'));
    expect(ready.state).toBe('running');
    expect(ready.model).toBe('vision-test');
    expect(ready.hibernation.state).toBe('waking');
    expect(ready.startup?.state).toBe('ready');

    const lease = StatusSchema.parse(json(PROTOCOL, 'status-lease.json'));
    expect(lease.lease.holders.length).toBeGreaterThan(0);

    const catalog = ModelsSchema.parse(json(PROTOCOL, 'models-catalog.json'));
    expect(catalog.default_model).toBe('llama-test');
    expect(catalog.models.map((row) => row.key)).toContain('llama-test');
    expect(catalog.models.every((row) => row.availability !== 'unknown')).toBe(true);
  });

  it('the day of the public port reads with the Roles screen\'s schema, and keeps its figures', () => {
    const usage = files(PROTOCOL, 'gateway-usage-');
    expect(usage.length).toBeGreaterThanOrEqual(2);
    for (const file of usage) {
      expect(RoleUsageSchema.safeParse(json(PROTOCOL, file)).success, file).toBe(true);
    }

    const idle = RoleUsageSchema.parse(json(PROTOCOL, 'gateway-usage-idle.json'));
    expect(idle.requests).toEqual({});
    expect(idle.switches.last).toBeNull();
    expect(idle.switches.today).toBe(0);

    const day = RoleUsageSchema.parse(json(PROTOCOL, 'gateway-usage-day.json'));
    expect(day.requests).toEqual({ orchestrator: 1, 'vision-test': 1, worker: 2 });
    expect(day.requests_total).toEqual(day.requests);
    expect(day.switches.today).toBe(1);
    expect(day.switches.refused).toBe(1);
    expect(day.switches.last).toEqual({
      at_ms: 0,
      from: 'aster-7b',
      from_mode: null,
      to: 'borealis-35b',
      to_mode: null,
      role: 'orchestrator',
    });
  });

  it('reads a word it does not know as unknown, and a missing key as its default', () => {
    const status = StatusSchema.parse({ state: 'levitating', hibernation: null, lease: { holders: null } });
    expect(status.state).toBe('unknown');
    expect(status.hibernation.state).toBe('unknown');
    expect(status.lease.holders).toEqual([]);
    expect(status.model).toBeNull();
    expect(status.request_telemetry.gateway.started).toBe(0);
  });

  it('refuses a value of the wrong type', () => {
    expect(StatusSchema.safeParse({ model: 7 }).success).toBe(false);
    expect(ModelsSchema.safeParse({ models: 'many' }).success).toBe(false);
  });

  it('dashboards of the TUI fixtures, including the older daemon, parse with the schema', () => {
    const dashboards = files(TUI, '').filter((file) => file !== 'telemetry-history.json');
    expect(dashboards.length).toBeGreaterThanOrEqual(11);
    for (const file of dashboards) {
      const parsed = DashboardSchema.safeParse(json(TUI, file));
      expect(parsed.success, file).toBe(true);
    }
  });

  it('the TUI history fixture parses as a telemetry history', () => {
    const history = TelemetryHistorySchema.parse(json(TUI, 'telemetry-history.json'));
    expect(history.interval_ms).toBe(5000);
    expect(history.samples.length).toBe(720);
  });

  it('the energy ledger\'s documents read with the energy schemas, and keep their figures', () => {
    const day = EnergyHistorySchema.parse(json(PROTOCOL, 'energy-history-day.json'));
    expect(day.step).toBe('1h');
    expect(day.sources).toEqual({ cpu: 'hwmon', gpu: 'counter' });
    expect(day.currency).toBe('EUR');
    expect(day.prices.map((price) => price.per_kwh)).toEqual([0.3, 0.32]);
    expect(day.totals.total_wh).toBe(720);
    expect(day.totals.span_s).toBeGreaterThan(day.totals.recorded_s);
    expect(day.owners.map((owner) => owner.kind)).toEqual(['model', 'lent', 'none']);
    expect(day.owners[0]).toMatchObject({ model: 'example-27b', name: 'Example 27B' });
    // the total of the range is the sum of its buckets, as the daemon wrote it: the window adds nothing
    const wh = day.buckets.reduce((sum, bucket) => sum + (bucket.total_wh ?? 0), 0);
    expect(wh).toBeCloseTo(day.totals.total_wh ?? 0, 3);

    const empty = EnergyHistorySchema.parse(json(PROTOCOL, 'energy-history-empty.json'));
    expect(empty.sources).toEqual({ cpu: null, gpu: null });
    expect(empty.currency).toBeNull();
    expect(empty.totals.total_wh).toBeNull();
    expect(empty.totals.cpu_wh).toBeNull();
    expect(empty.buckets.every((bucket) => bucket.total_wh === null && bucket.recorded_s === 0)).toBe(true);

    const tariff = TariffViewSchema.parse(json(PROTOCOL, 'energy-tariff.json'));
    expect(tariff.current).toEqual({ per_kwh: 0.32, since_ms: 1_793_494_800_000 });
    expect(tariff.steps).toHaveLength(2);
  });

  it('the dashboards of the TUI fixtures carry the energy component and the priced figures, and an older daemon has none', () => {
    const ready = DashboardSchema.parse(json(TUI, 'running-ready.json'));
    expect(EnergyStateSchema.safeParse(ready.energy).success).toBe(true);
    expect(ready.energy?.tariff).toEqual({ per_kwh: 0.32, currency: 'EUR', since_ms: 0 });
    expect(ready.energy?.persistence.status).toBe('writable');
    expect(ready.telemetry?.electricity_rate).toMatchObject({ basis: 'cpu_and_gpu', approximate: false, few: false });
    expect(ready.telemetry?.electricity_rate?.measured_pct).toBeNull();
    expect(ready.telemetry?.energy_cost_since_load).toMatchObject({ currency: 'EUR', basis: 'cpu_and_gpu' });
    expect(ElectricityRateSchema.safeParse(ready.telemetry?.electricity_rate).success).toBe(true);
    expect(SessionCostSchema.safeParse(ready.telemetry?.energy_cost_since_load).success).toBe(true);

    const old = DashboardSchema.parse(json(TUI, 'old-daemon.json'));
    expect(old.energy).toBeNull();
  });
});
