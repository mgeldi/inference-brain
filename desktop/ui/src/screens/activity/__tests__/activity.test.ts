import { describe, expect, it } from 'vitest';

import type { TelemetryHistory } from '../../../api';
import type { LeaseRecord, LogLine } from '../../../api/activity';
import { activityFixture, activityOptions } from '../../../api/fixtureActivity';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { endPoint, linePath, runs, niceAxis, type Plot } from '../../../components/charts/path';
import { createI18n } from '../../../i18n';
import { endpointRows } from '../endpoints';
import { eventRows, filterEvents } from '../events';
import { gatewayFacts, rejectionWords } from '../gateway';
import { leaseRows, lentToday } from '../leases';
import { LOG_CAP, appendCapped, filterLog, lastId, sourcesOf } from '../log';
import { formatAmount, parseAmount } from '../../energy/price';
import {
  RANGE_5_MIN_MS,
  RANGE_1_H_MS,
  RANGE_24_H_MS,
  availableRanges,
  defaultRange,
  gridOf,
  leaseGaps,
  speedFigures,
} from '../series';
import { daysBefore, spanOf, whenOf } from '../time';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const en = createI18n('en');
const de = createI18n('de');

function sample(t: number, patch: Partial<TelemetryHistory['samples'][number]> = {}): TelemetryHistory['samples'][number] {
  return {
    t_ms: t,
    prompt_tps: null,
    decode_tps: 100,
    prompt_s: null,
    decode_s: null,
    gpu_util: null,
    power_w: 200,
    energy_mj: null,
    generated: null,
    ...patch,
  };
}

function history(samples: TelemetryHistory['samples'], interval = 5000): TelemetryHistory {
  return { interval_ms: interval, generation: 1, samples };
}

/** `count` samples, `interval` apart, the newest at `end`. */
function run(count: number, end: number, interval = 5000, patch: (index: number) => Partial<TelemetryHistory['samples'][number]> = () => ({})) {
  return Array.from({ length: count }, (_, index) => sample(end - (count - 1 - index) * interval, patch(index)));
}

const NOW = Date.UTC(2026, 9, 31, 14, 30);

describe('the ranges the data can fill', () => {
  it('has 5 min always, the hour with more than ten minutes of data, and 24 h only with a persisted history', () => {
    const hour = history(run(720, NOW));
    const short = history(run(40, NOW));
    const day = history(run(720, NOW, 120_000), 120_000);

    expect(availableRanges(null, null)).toEqual(['m5']);
    expect(availableRanges(short, null)).toEqual(['m5']);
    expect(availableRanges(hour, null)).toEqual(['m5', 'h1']);
    expect(availableRanges(hour, day)).toEqual(['m5', 'h1', 'd1']);
    expect(availableRanges(hour, history([]))).toEqual(['m5', 'h1']);
  });

  it('offers the hour and the day over the energy ledger once it holds ten minutes, with or without a speed history', () => {
    const ledger = (sinceMs: number | null) => ({
      tariff: null,
      sources: { cpu: 'hwmon', gpu: 'counter' } as const,
      persistence: { status: 'writable', error: null } as const,
      recorded_since_ms: sinceMs,
    });

    expect(availableRanges(null, null, ledger(NOW - 9 * MINUTE), NOW)).toEqual(['m5']);
    expect(availableRanges(null, null, ledger(NOW - 10 * MINUTE), NOW)).toEqual(['m5', 'h1', 'd1']);
    expect(availableRanges(null, null, ledger(null), NOW)).toEqual(['m5']);
    expect(availableRanges(null, null, null, NOW)).toEqual(['m5']);
  });

  it('opens on the hour when there is one', () => {
    expect(defaultRange(['m5'])).toBe('m5');
    expect(defaultRange(['m5', 'h1', 'd1'])).toBe('h1');
  });
});

describe('the grid the charts draw', () => {
  it('has one slot per interval of the range, the newest sample in the last', () => {
    const grid = gridOf(history(run(720, NOW)), RANGE_1_H_MS, NOW);
    expect(grid.count).toBe(720);
    expect(grid.endMs).toBe(NOW);
    expect(grid.decode.every((value) => value === 100)).toBe(true);
    expect(grid.times.at(-1)).toBe(NOW);
    expect(gridOf(history(run(60, NOW)), RANGE_5_MIN_MS, NOW).count).toBe(60);
    expect(gridOf(history(run(720, NOW, 120_000), 120_000), RANGE_24_H_MS, NOW).count).toBe(720);
  });

  it('keeps an idle sample as a gap in speed, not a zero', () => {
    const samples = run(10, NOW, 5000, (index) => (index === 4 ? { decode_tps: 0, prompt_tps: 0, power_w: 31 } : {}));
    const grid = gridOf(history(samples), 10 * 5000, NOW);
    expect(grid.decode[4]).toBeNull();
    expect(grid.decode[3]).toBe(100);
  });

  it('is not moved by the jitter of the daemon sample times', () => {
    const jittered = run(60, NOW, 5000).map((entry, index) => ({ ...entry, t_ms: entry.t_ms + ((index * 37) % 61) - 30 }));
    const grid = gridOf(history(jittered), RANGE_5_MIN_MS, NOW + 3000);
    expect(grid.decode.filter((value) => value === null)).toHaveLength(0);
  });

  it('leaves room for the silence after the newest sample once the daemon has stopped sampling', () => {
    const quiet = gridOf(history(run(60, NOW - 60_000)), RANGE_5_MIN_MS, NOW);
    expect(quiet.endMs).toBe(NOW);
    expect(quiet.decode.slice(-12).every((value) => value === null)).toBe(true);
    expect(quiet.decode.at(-13)).toBe(100);
    // A reader that is 7 s behind is on time, not in a gap.
    const late = gridOf(history(run(60, NOW - 7000)), RANGE_5_MIN_MS, NOW);
    expect(late.decode.at(-1)).toBe(100);
  });

  it('is empty, with its frame, without a history', () => {
    const grid = gridOf(null, RANGE_5_MIN_MS, NOW);
    expect(grid.count).toBe(60);
    expect(grid.decode.every((value) => value === null)).toBe(true);
    expect(speedFigures(grid).hasData).toBe(false);
  });
});

describe('speed figures', () => {
  it('are the mean and peak of what was decoded and the mean of the prompts', () => {
    const samples = run(4, NOW, 5000, (index) => ({ decode_tps: [100, 120, 0, 140][index] ?? 0, prompt_tps: index === 0 ? 2800 : 0 }));
    const figures = speedFigures(gridOf(history(samples), 4 * 5000, NOW));
    expect(figures.average).toBeCloseTo(120);
    expect(figures.peak).toBe(140);
    expect(figures.prompt).toBe(2800);
    expect(figures.hasData).toBe(true);
  });
});

describe('lease_gap_is_drawn_and_labelled', () => {
  const plot: Plot = { left: 0, right: 600, top: 0, bottom: 150 };
  const options = activityOptions('?history=day');
  const slice = activityFixture({ now: () => NOW, leaseSinceMs: () => null }, options);

  async function day(): Promise<{ history: TelemetryHistory; leases: readonly LeaseRecord[] }> {
    const [long, leases] = await Promise.all([slice?.longHistory?.(), slice?.leases?.()]);
    if (long === undefined || leases === undefined) throw new Error('the fixture has no day');
    return { history: long, leases: leases.leases };
  }

  it('breaks the line where the card was lent and labels the break with its holder and time', async () => {
    const { history: long, leases } = await day();
    const grid = gridOf(long, RANGE_24_H_MS, NOW);
    const axis = niceAxis(Math.max(...grid.decode.flatMap((value) => value ?? [])));
    const drawn = runs(grid.decode, axis.max, plot);
    // Three leases in the last 24 h: the line is in four runs, each lease a hole between them.
    expect(drawn.length).toBeGreaterThanOrEqual(3);
    expect(linePath(drawn).split('M').length - 1).toBe(drawn.length);
    expect(endPoint(drawn)).not.toBeNull();

    const gaps = leaseGaps(grid, leases, [], NOW);
    expect(gaps.length).toBeGreaterThanOrEqual(2);
    const comfy = gaps.find((gap) => gap.holder === 'ComfyUI');
    expect(comfy?.ongoing).toBe(false);
    expect(comfy?.toMs).toBe(NOW - 95 * MINUTE);
    expect(comfy !== undefined && spanOf(en, comfy.fromMs, comfy.toMs, NOW)).toMatch(/^\d{2}:\d{2}–\d{2}:\d{2}$/);
  });

  it('draws a lease that lasts as a gap that runs on to now', async () => {
    const since = NOW - 40 * MINUTE;
    const lent = activityFixture({ now: () => NOW, leaseSinceMs: () => since }, options);
    const long = await lent?.longHistory?.();
    if (long === undefined) throw new Error('no history');
    const grid = gridOf(long, RANGE_24_H_MS, NOW);
    expect(grid.endMs).toBe(NOW);
    expect(grid.decode.at(-1)).toBeNull();
    const gaps = leaseGaps(grid, [], [{ holder: 'ComfyUI', sinceMs: since }], NOW);
    expect(gaps).toEqual([{ holder: 'ComfyUI', fromMs: since, toMs: NOW, ongoing: true }]);
  });

  it('labels no gap for a lease the chart still has samples for', () => {
    const grid = gridOf(history(run(60, NOW)), RANGE_5_MIN_MS, NOW);
    const ended: LeaseRecord[] = [{ id: 'a', holder: 'ComfyUI', pid: 1, started_ms: NOW - 120_000, ended_ms: NOW - 60_000, end: 'returned', restore_ms: null }];
    expect(leaseGaps(grid, ended, [], NOW)).toEqual([]);
  });

  it('labels no lease outside the range', async () => {
    const { history: long, leases } = await day();
    const grid = gridOf(long, 30 * MINUTE, NOW);
    expect(leaseGaps(grid, leases, [], NOW)).toEqual([]);
  });
});

describe('leases', () => {
  const records: LeaseRecord[] = [
    { id: 'old', holder: 'Blender', pid: 1, started_ms: NOW - 30 * HOUR, ended_ms: NOW - 29 * HOUR, end: 'expired', restore_ms: null },
    { id: 'new', holder: 'ComfyUI', pid: 2, started_ms: NOW - 2 * HOUR, ended_ms: NOW - 100 * MINUTE, end: 'taken_back', restore_ms: 1900 },
  ];

  it('are listed newest first with their duration and how they ended', () => {
    const rows = leaseRows(records);
    expect(rows.map((row) => row.id)).toEqual(['new', 'old']);
    expect(rows[0]?.durationMs).toBe(20 * MINUTE);
    expect(rows[0]?.end).toBe('taken_back');
  });

  it('count today from midnight, the lease that lasts up to now', () => {
    const midnight = new Date(NOW).setHours(0, 0, 0, 0);
    const lasting = NOW - 30 * MINUTE;
    const total = lentToday(records, [lasting], NOW);
    const ended = Math.max(0, Math.min(NOW - 100 * MINUTE, NOW) - Math.max(NOW - 2 * HOUR, midnight));
    expect(total).toBe(ended + 30 * MINUTE);
  });
});

describe('time', () => {
  it('writes today as a clock, yesterday with its word, and older days with their date', () => {
    expect(daysBefore(NOW - HOUR, NOW)).toBe(0);
    expect(whenOf(en, NOW, NOW)).toMatch(/^\d{2}:\d{2}$/);
    expect(whenOf(en, NOW - 24 * HOUR, NOW)).toMatch(/^yesterday \d{2}:\d{2}$/);
    expect(whenOf(de, NOW - 24 * HOUR, NOW)).toMatch(/^gestern \d{2}:\d{2}$/);
    expect(whenOf(en, NOW - 72 * HOUR, NOW)).toMatch(/^[A-Z][a-z]+ \d{1,2} \d{2}:\d{2}$/);
  });
});

describe('no_telemetry_endpoint_shows_reason_not_zero', () => {
  it('says "reported no speed" with the engine code for the public model of a scenario whose engine reports none', async () => {
    const scenario = await loadScenario('notel');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const live = liveStateOf({ connection: 'connected', dashboard: scenario.dashboard, product: scenario.product });
    const rows = endpointRows(scenario.dashboard, live, scenario.product, 42);
    const main = rows.find((row) => row.role === 'main');
    expect(main?.speed.kind).toBe('gap');
    expect(main?.speed).toMatchObject({ code: 'not_read' });
  });

  it('shows a speed only when the engine reports one, and counts of a sidecar nobody read as unknown, never zero', async () => {
    const scenario = await loadScenario('ready');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const live = liveStateOf({ connection: 'connected', dashboard: scenario.dashboard, product: scenario.product });
    const rows = endpointRows(scenario.dashboard, live, scenario.product, 118.4);
    expect(rows.map((row) => row.role)).toEqual(['main', 'sidecar']);
    expect(rows[0]?.speed).toEqual({ kind: 'value', perSecond: 118.4 });
    expect(rows[1]).toMatchObject({ running: null, waiting: null, total: null, speed: { kind: 'none' } });
    expect(rows[0]?.total).toBe(scenario.dashboard.status.request_telemetry.gateway.started);
  });

  it('takes the sidecar engine gap from the kind it declares in the product snapshot, and never invents counts for it', async () => {
    const scenario = await loadScenario('ready');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const live = liveStateOf({ connection: 'connected', dashboard: scenario.dashboard, product: scenario.product });
    // The sidecar of the scenario runs FreeToken, which declares a source: no gap to state.
    expect(endpointRows(scenario.dashboard, live, scenario.product, null)[1]).toMatchObject({ running: null, waiting: null, total: null, speed: { kind: 'none' } });
    // The same sidecar on an engine that declares a gap says why it reports no speed; its counts stay unknown.
    const silent = {
      ...scenario.product,
      support: scenario.product.support.map((entry) =>
        entry.backend === 'freetoken' ? { ...entry, request_telemetry: { source: null, gap: { code: 'not_read', reason: 'Words of the daemon.' } } } : entry,
      ),
    };
    expect(endpointRows(scenario.dashboard, live, silent, null)[1]).toMatchObject({
      running: null,
      waiting: null,
      total: null,
      speed: { kind: 'gap', code: 'not_read', reason: 'Words of the daemon.' },
    });
    // A shell that states no declaration says nothing of the sidecar's speed.
    const unsaid = { ...scenario.product, support: scenario.product.support.map((entry) => ({ ...entry, request_telemetry: null })) };
    expect(endpointRows(scenario.dashboard, live, unsaid, null)[1]?.speed).toEqual({ kind: 'none' });
  });

  it('has no row for a main model that is not loaded and shows no speed while the model is not serving', async () => {
    const scenario = await loadScenario('sleeping');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const live = liveStateOf({ connection: 'connected', dashboard: scenario.dashboard, product: scenario.product });
    const main = endpointRows(scenario.dashboard, live, scenario.product, 99).find((row) => row.role === 'main');
    expect(main).toMatchObject({ running: null, waiting: null, speed: { kind: 'none' } });
  });
});

describe('event_filter_and_log_search', () => {
  it('keeps warnings, or errors, or everything, and gives every kind a title', async () => {
    const scenario = await loadScenario('ready');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const base = scenario.dashboard.events?.events ?? [];
    const latest = Math.max(...base.map((event) => event.timestamp_ms));
    const dashboard = {
      ...scenario.dashboard,
      events: {
        events: [
          ...base,
          { id: 90, timestamp_ms: latest + 1000, kind: 'preflight_warning', severity: 'warn', message: 'need 24.6 GiB free 22.7 GiB', model: null, pid: null, duration_ms: null },
          { id: 91, timestamp_ms: latest + 2000, kind: 'ninfer_install_failed', severity: 'error', message: 'nvcc not found', model: null, pid: null, duration_ms: null },
        ],
      },
    };
    const rows = eventRows(dashboard, en);
    expect(rows[0]?.id).toBe(91);
    expect(rows[0]).toMatchObject({ severity: 'error', title: 'nvcc not found', glyph: 'error' });
    expect(rows[1]).toMatchObject({ severity: 'warn', title: 'Memory check', detail: 'need 24.6 GiB free 22.7 GiB' });
    expect(filterEvents(rows, 'all')).toHaveLength(rows.length);
    expect(filterEvents(rows, 'warn').map((row) => row.id)).toEqual([90]);
    expect(filterEvents(rows, 'error').map((row) => row.id)).toEqual([91]);
    expect(rows.every((row) => row.title !== '')).toBe(true);
  });

  const lines: LogLine[] = [
    { id: 1, t_ms: 1, level: 'info', source: 'gateway', message: 'POST /v1/chat/completions 200 in 2.41 s' },
    { id: 2, t_ms: 2, level: 'warn', source: 'gateway', message: '503 switch_dwell model=swarm' },
    { id: 3, t_ms: 3, level: 'error', source: 'installer', message: 'nvcc not found, install aborted' },
    { id: 4, t_ms: 4, level: 'info', source: 'llama.cpp', message: 'slot 1: decode 412 tok' },
  ];

  it('filters the log by source, by level and above, and by search in the message or source in any case', () => {
    const all = { source: null, level: 'info', search: '' } as const;
    expect(filterLog(lines, all)).toHaveLength(4);
    expect(filterLog(lines, { ...all, source: 'gateway' }).map((line) => line.id)).toEqual([1, 2]);
    expect(filterLog(lines, { ...all, level: 'warn' }).map((line) => line.id)).toEqual([2, 3]);
    expect(filterLog(lines, { ...all, level: 'error' }).map((line) => line.id)).toEqual([3]);
    expect(filterLog(lines, { ...all, search: 'NVCC' }).map((line) => line.id)).toEqual([3]);
    expect(filterLog(lines, { ...all, search: 'llama' }).map((line) => line.id)).toEqual([4]);
    expect(filterLog(lines, { ...all, search: '  ' })).toHaveLength(4);
    expect(filterLog(lines, { source: 'gateway', level: 'warn', search: 'dwell' }).map((line) => line.id)).toEqual([2]);
  });

  it('names the sources from the newest line, once each', () => {
    expect(sourcesOf(lines)).toEqual(['gateway', 'installer', 'llama.cpp']);
    expect(sourcesOf([...lines, { id: 5, t_ms: 5, level: 'info', source: 'daemon', message: 'x' }])[0]).toBe('daemon');
  });
});

describe('live_log_tail_does_not_grow_without_bound', () => {
  const lineOf = (id: number): LogLine => ({ id, t_ms: id, level: 'info', source: 'daemon', message: `line ${String(id)}` });

  it('keeps the newest lines up to the cap and no more however much comes in', () => {
    let lines: readonly LogLine[] = [];
    for (let id = 1; id <= 5000; id += 7) {
      lines = appendCapped(lines, Array.from({ length: 7 }, (_, offset) => lineOf(id + offset)));
      expect(lines.length).toBeLessThanOrEqual(LOG_CAP);
    }
    expect(lines).toHaveLength(LOG_CAP);
    expect(lastId(lines)).toBe(5005);
    expect(lines[0]?.id).toBe(5005 - LOG_CAP + 1);
  });

  it('does not add a line it already has, and asks for the lines after the newest id', () => {
    const first = appendCapped([], [lineOf(1), lineOf(2), lineOf(3)]);
    expect(appendCapped(first, [lineOf(2), lineOf(3)])).toBe(first);
    expect(appendCapped(first, [lineOf(3), lineOf(4)]).map((line) => line.id)).toEqual([1, 2, 3, 4]);
    expect(lastId([])).toBeNull();
  });

  it('is fed by the fixture log a read at a time, each read giving only the lines since the last', async () => {
    let now = NOW;
    const slice = activityFixture({ now: () => now, leaseSinceMs: () => null }, activityOptions(''));
    const first = await slice?.logTail?.(null, 200);
    const newest = lastId(first?.lines ?? []);
    expect(first?.lines).toHaveLength(200);
    now += 6000;
    const next = await slice?.logTail?.(newest, 200);
    expect(next?.lines.map((line) => line.id)).toEqual([1, 2, 3, 4].map((offset) => (newest ?? 0) + offset));
  });
});

describe('the price field', () => {
  it('reads a comma or a point and refuses everything that is not a price', () => {
    expect(parseAmount('0.32')).toBe(0.32);
    expect(parseAmount(' 0,32 ')).toBe(0.32);
    expect(parseAmount('1')).toBe(1);
    for (const bad of ['', 'abc', '-1', '1,000.50', '0.3.2', '11', '1e3', '0,']) expect(parseAmount(bad), bad).toBeNull();
  });

  it('is shown the way the language writes it', () => {
    expect(formatAmount(0.32, 'en-US')).toBe('0.32');
    expect(formatAmount(0.32, 'de-DE')).toBe('0,32');
  });
});

describe('the gateway facts', () => {
  it('are the gateway counters of the dashboard, and the reasons have words in both languages', async () => {
    const scenario = await loadScenario('ready');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const gateway = scenario.dashboard.status.request_telemetry.gateway;
    expect(gatewayFacts(scenario.dashboard)).toEqual({ inFlight: gateway.in_flight, lastMinute: gateway.started_1m, lastHour: gateway.started_1h, failed: gateway.failed });
    expect(rejectionWords('switch_dwell', en)).toBe('because of the switch rule');
    expect(rejectionWords('switch_dwell', de)).toBe('wegen der Wechselregel');
    expect(rejectionWords('something_new', en)).toBe('something_new');
  });
});

describe('the fixture daemon of the Activity page', () => {
  it('has none of the reads with ?activity=off, no log with ?logs=off and a day only with ?history=day', () => {
    const host = { now: () => NOW, leaseSinceMs: () => null };
    expect(activityFixture(host, activityOptions('?activity=off'))).toBeUndefined();
    const plain = activityFixture(host, activityOptions(''));
    expect(plain?.longHistory).toBeUndefined();
    expect(plain?.logTail).toBeDefined();
    expect(activityFixture(host, activityOptions('?logs=off'))?.logTail).toBeUndefined();
    expect(activityFixture(host, activityOptions('?history=day'))?.longHistory).toBeDefined();
  });

  it('keeps no price of its own: the price is the daemon\'s tariff (fixtureEnergy.ts)', () => {
    const host = { now: () => NOW, leaseSinceMs: () => null };
    expect(activityFixture(host, activityOptions(''))).not.toHaveProperty('price');
    expect(activityOptions('?price=none')).not.toHaveProperty('price');
  });

  it('reads its documents with the tolerant schemas: counters, leases and the day all parse', async () => {
    const slice = activityFixture({ now: () => NOW, leaseSinceMs: () => null }, activityOptions('?history=day'));
    const counters = await slice?.counters?.();
    expect(counters?.rejected?.reasons.map((entry) => entry.reason)).toEqual(['switch_dwell', 'gpu_lease_active']);
    const leases = await slice?.leases?.();
    expect(leases?.leases.map((lease) => lease.end)).toEqual(['returned', 'expired', 'taken_back', 'holder_gone']);
    const long = await slice?.longHistory?.();
    expect(long?.samples.length).toBeGreaterThan(600);
    expect(long?.samples.length).toBeLessThan(720);
  });
});
