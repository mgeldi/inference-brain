import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import type { GatewayInfo, TelemetryHistory } from '../../api';
import {
  RANGES,
  addressOf,
  availableRanges,
  contextOf,
  gpuMemoryOf,
  requestsIn,
  rowOf,
  servedNamesOf,
  speedOf,
  tokensShort,
} from './homeData';
import { createI18n } from '../../i18n';

const format = createI18n('en').format;

function history(samples: readonly { t: number; decode: number | null; prompt?: number | null; generated?: number }[]): TelemetryHistory {
  return {
    interval_ms: 5000,
    generation: 1,
    samples: samples.map((sample) => ({
      t_ms: sample.t,
      decode_tps: sample.decode,
      prompt_tps: sample.prompt ?? null,
      prompt_s: null,
      decode_s: null,
      gpu_util: null,
      power_w: null,
      energy_mj: null,
      generated: sample.generated ?? null,
    })),
  };
}

describe('the public address an app types', () => {
  const gateway = (address: string, port = 8081): GatewayInfo => ({ listening: true, address, port, auth: 'token', lan_exposed: false });

  it('is the port on its host, with the OpenAI path', () => {
    expect(addressOf(gateway('127.0.0.1'))).toBe('http://127.0.0.1:8081/v1');
  });

  it('answers on loopback when the port listens everywhere, and brackets an IPv6 host', () => {
    expect(addressOf(gateway('0.0.0.0'))).toBe('http://127.0.0.1:8081/v1');
    expect(addressOf(gateway('::'))).toBe('http://127.0.0.1:8081/v1');
    expect(addressOf(gateway('::1', 9000))).toBe('http://[::1]:9000/v1');
  });
});

describe('the GPU memory of the scenarios', () => {
  it('keeps an unavailable WDDM process allocation distinct from a measured zero', async () => {
    const { dashboard } = await loadScenario('ready');
    const base = dashboard ?? failure();
    const gpu = { ...(base.gpu ?? failure()), model_memory_mib: null };
    expect(gpuMemoryOf({ ...base, gpu })?.modelUnknown).toBe(true);
    expect(gpuMemoryOf({ ...base, gpu: { ...gpu, model_memory_mib: 0 } })?.modelUnknown).toBe(false);
  });

  it('draws the share the daemon attributed when the driver lists no per-process memory (WDDM)', async () => {
    // "Still nothing is blue": under WDDM the board names the model's process and no memory of it;
    // the daemon attributes the rise of the launch's load, and the model's part is that figure.
    const { dashboard } = await loadScenario('ready');
    const base = dashboard ?? failure();
    const gpu = { ...(base.gpu ?? failure()), model_memory_mib: null, model_rss_mib: null, model_share_mib: 15_000, model_share_source: 'load_rise' as const };
    const memory = gpuMemoryOf({ ...base, gpu });
    expect(memory).toMatchObject({ usedMib: 17408, modelMib: 15_000, modelUnknown: false, othersMib: 2408 });
    // A share past the use is clamped to it: the parts never add up to more than the head figure.
    expect(gpuMemoryOf({ ...base, gpu: { ...gpu, model_share_mib: 40_000 } })).toMatchObject({ modelMib: 17408, othersMib: 0 });
  });
  it('splits the card into the model and the rest while a model runs', async () => {
    const { dashboard } = await loadScenario('ready');
    const memory = gpuMemoryOf(dashboard ?? failure());

    expect(memory).toMatchObject({ totalMib: 32768, usedMib: 17408, modelMib: 16384, loans: [], othersMib: 1024 });
  });

  it('names the app that borrowed the card and counts what it holds apart from the others', async () => {
    const { dashboard } = await loadScenario('lease');
    const memory = gpuMemoryOf(dashboard ?? failure());

    expect(memory?.loans).toEqual([{ holder: 'render-job', mib: 8192 }]);
    expect(memory?.modelMib).toBe(0);
    expect(memory?.othersMib).toBe(1024);
  });

  it('is unknown when the daemon could not read the card, never zero', async () => {
    const { dashboard } = await loadScenario('ready');
    const base = dashboard ?? failure();
    const unreadable = { ...base, gpu: base.gpu === null ? null : { ...base.gpu, available: false } };

    expect(gpuMemoryOf(unreadable)).toBeNull();
    expect(gpuMemoryOf({ ...base, gpu: null })).toBeNull();
  });
});

describe('the context of a loaded model', () => {
  it('is the window the model was started with and the highest use since', async () => {
    const { dashboard } = await loadScenario('ready');
    const base = dashboard ?? failure();

    expect(contextOf(base, rowOf(base, 'strata-swift-1-5-iq3-s'))).toEqual({ peakTokens: 8192, totalTokens: 32768 });
  });

  it('does not invent a peak for an engine that reports none', async () => {
    const { dashboard } = await loadScenario('notel');
    const base = dashboard ?? failure();

    expect(contextOf(base, rowOf(base, 'cinder-27b-awq')).peakTokens).toBeNull();
  });

  it('counts tokens in 1024s, as contexts are sold', () => {
    expect(tokensShort(262144, format, 'K')).toBe('256K');
    expect(tokensShort(131072, format, 'K')).toBe('128K');
    expect(tokensShort(18432, format, 'K')).toBe('18K');
    expect(tokensShort(8192, format, 'K')).toBe('8K');
    expect(tokensShort(900, format, 'K')).toBe('900');
    expect(tokensShort(1500, format, 'K')).toBe('1.5K');
  });
});

describe('the speed of a time range', () => {
  const start = 1_000_000_000_000;

  it('offers the hour only once more than ten minutes of samples exist', () => {
    const short = history(Array.from({ length: 100 }, (_, index) => ({ t: start + index * 5000, decode: 100 })));
    const long = history(Array.from({ length: 200 }, (_, index) => ({ t: start + index * 5000, decode: 100 })));

    expect(availableRanges(null)).toEqual(['m5']);
    expect(availableRanges(short)).toEqual(['m5']);
    expect(availableRanges(long)).toEqual(['m5', 'h1']);
  });

  it('turns idle samples into gaps, never into zeros, and reads average, peak and prompt from what was decoded', () => {
    const view = speedOf(
      history([
        { t: start, decode: 100, prompt: 2000 },
        { t: start + 5000, decode: 0, prompt: 0 },
        { t: start + 10_000, decode: null },
        { t: start + 15_000, decode: 140, prompt: 3000 },
      ]),
      RANGES.m5,
    );

    expect(view.values).toEqual([100, null, null, 140]);
    expect(view.average).toBe(120);
    expect(view.peak).toBe(140);
    expect(view.promptAverage).toBe(2500);
    expect(view.latest).toEqual({ value: 140, atMs: start + 15_000 });
  });

  it('keeps the last reading of the whole history when the range itself is idle', () => {
    const samples = [
      { t: start, decode: 90 },
      ...Array.from({ length: 70 }, (_, index) => ({ t: start + 5000 * (index + 1), decode: null })),
    ];
    const view = speedOf(history(samples), RANGES.m5);

    expect(view.values.every((value) => value === null)).toBe(true);
    expect(view.average).toBeNull();
    expect(view.latest).toEqual({ value: 90, atMs: start });
  });

  it('reads a finished answer at the highest sample of its run, not at its mostly idle last one', () => {
    // FreeToken reports no speed per request: its answer left two samples, the closing one 0.3 t/s.
    const view = speedOf(
      history([
        { t: start, decode: 12.6 },
        { t: start + 5000, decode: 0.3 },
        { t: start + 10_000, decode: null },
      ]),
      RANGES.m5,
    );

    expect(view.latest).toEqual({ value: 12.6, atMs: start + 5000 });
  });

  it('says no speed for answers too short for one, as the requests do, and one for a long answer', () => {
    // A llama.cpp model whose speed comes from the samples: a 16-token answer, then a 4-token one.
    const short = history([
      { t: start, decode: null, generated: 100 },
      { t: start + 5000, decode: 310, generated: 116 },
      { t: start + 10_000, decode: null, generated: 116 },
      { t: start + 15_000, decode: 282.3, generated: 120 },
      { t: start + 20_000, decode: null, generated: 120 },
    ]);
    const view = speedOf(short, RANGES.m5);

    expect(view.values.every((value) => value === null)).toBe(true);
    expect(view.average).toBeNull();
    expect(view.peak).toBeNull();
    expect(view.latest).toBeNull();

    const long = history([
      { t: start, decode: null, generated: 120 },
      { t: start + 5000, decode: 291.6, generated: 1580 },
      { t: start + 10_000, decode: 292.4, generated: 2620 },
      { t: start + 15_000, decode: null, generated: 2620 },
    ]);
    const after = speedOf(long, RANGES.m5);

    expect(after.peak).toBe(292.4);
    expect(after.latest).toEqual({ value: 292.4, atMs: start + 10_000 });
  });

  it('has nothing for a daemon with no history', () => {
    const view = speedOf(null, RANGES.m5);

    expect(view).toMatchObject({ values: [], latest: null, average: null, peak: null, endMs: null });
  });

  it('counts the recent requests of the range, and says when the list may have dropped some', () => {
    const recent = [{ ended_ms: 100_000 }, { ended_ms: 90_000 }, { ended_ms: 10_000 }];

    expect(requestsIn(recent, 100_000, 60_000, 32)).toEqual({ count: 2, capped: false });
    expect(requestsIn(recent, 100_000, 60_000, 2)).toEqual({ count: 2, capped: false });
    expect(requestsIn(recent, 100_000, 1_000_000, 3)).toEqual({ count: 3, capped: true });
    expect(requestsIn([], 100_000, 60_000, 32)).toBeNull();
    expect(requestsIn(undefined, 100_000, 60_000, 32)).toBeNull();
  });
});

describe('the speed history of the ready scenario', () => {
  it('has a continuous five minutes and an idle stretch in the older hour', async () => {
    const scenario = await loadScenario('ready');
    const full = scenario.telemetry_history;
    const view = speedOf(full, RANGES.m5);
    const hour = speedOf(full, RANGES.h1);

    expect(view.values.every((value) => value !== null)).toBe(true);
    expect(hour.values.some((value) => value === null)).toBe(true);
    expect(view.latest?.value).toBe(128);
  });
});

function failure(): never {
  throw new Error('the scenario has no dashboard');
}

describe('the names a client sends (AA1)', () => {
  it('takes the first served name out of an alias list and keeps the rest as extras', () => {
    expect(servedNamesOf('swift-coder-1-5,swift-fast,swift-iq3-262k', 'swift-coder-1-5')).toEqual({
      served: 'swift-coder-1-5',
      extra: ['swift-fast', 'swift-iq3-262k'],
    });
  });

  it('is the one name when the list holds one, and the key when it holds none', () => {
    expect(servedNamesOf('aster-35b-a3b', 'aster-35b-a3b')).toEqual({ served: 'aster-35b-a3b', extra: [] });
    expect(servedNamesOf('', 'aster-key')).toEqual({ served: 'aster-key', extra: [] });
    expect(servedNamesOf(' , ', 'aster-key')).toEqual({ served: 'aster-key', extra: [] });
  });

  it('trims the spaces a list carries and drops its empty parts', () => {
    expect(servedNamesOf(' first , second ,, third ', 'k')).toEqual({ served: 'first', extra: ['second', 'third'] });
  });
});
