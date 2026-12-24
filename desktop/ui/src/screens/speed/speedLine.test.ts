import { describe, expect, it } from 'vitest';

import type { Dashboard, TelemetryHistory } from '../../api';
import { runningNowOf, sampledSpeeds, speedLineOf } from './speedLine';

const sample = (t_ms: number, generated: number | null, decode_s: number | null): TelemetryHistory['samples'][number] => ({
  t_ms,
  prompt_tps: null,
  decode_tps: 1,
  prompt_s: null,
  decode_s,
  gpu_util: null,
  power_w: null,
  energy_mj: null,
  generated,
});
const history = (samples: TelemetryHistory['samples']): TelemetryHistory => ({ interval_ms: 5000, generation: 1, samples });

describe('the samples of a running answer', () => {
  it('count by the time the engine decoded, not by the wall clock', () => {
    // 200 tokens in two of the five seconds: 100 t/s, not 40.
    expect(sampledSpeeds(history([sample(0, 0, 0), sample(5000, 200, 2)]), 0, 10_000)).toEqual([[5000, 100]]);
  });

  it('leave out an idle stretch, the edge of an answer, an unknown counter and a restarted one', () => {
    const samples = [sample(0, 0, 0), sample(5000, 0, 0), sample(10_000, 4, 0.1), sample(15_000, null, null), sample(20_000, 500, 5), sample(25_000, 10, 0.1)];
    expect(sampledSpeeds(history(samples), 0, 30_000)).toEqual([]);
    expect(sampledSpeeds(null, 0, 1)).toEqual([]);
  });
});

describe('the line of the speed chart', () => {
  it('runs through the dots and the samples, and keeps the dots apart', () => {
    const line = speedLineOf({ times: [20_000], decode: [120] }, [[10_000, 100], [15_000, 110]], 30_000);
    expect(line.times).toEqual([10_000, 15_000, 20_000]);
    expect(line.dots).toEqual([null, null, 120]);
    expect(line.trend).toEqual([100, 105, 110]);
  });

  it('breaks over a pause longer than its window and joins a shorter one', () => {
    const joined = speedLineOf({ times: [0, 30_000], decode: [100, 120] }, [], 30_000);
    expect(joined.trend).not.toContain(null);
    const broken = speedLineOf({ times: [0, 30_001], decode: [100, 120] }, [], 30_000);
    expect(broken.times).toEqual([0, 1, 30_001]);
    expect(broken.trend).toEqual([100, null, 120]);
  });
});

describe('the speed of the answer that is written now', () => {
  const telemetry = (phase: string, decode_tps: number | null, stale = false): Dashboard['telemetry'] =>
    ({ stale, current: { phase, decode_tps, prompt_tps: null, processing_requests: 1, queued_requests: 0 } }) as unknown as Dashboard['telemetry'];

  it('is the engine\'s own figure while it decodes, and none while it reads the prompt', () => {
    expect(runningNowOf(telemetry('decode', 88))).toEqual({ speed: 88 });
    expect(runningNowOf(telemetry('prefill', 88)), 'the prompt is still read').toEqual({ speed: null });
    expect(runningNowOf(telemetry('decode', 0))).toBeNull();
    expect(runningNowOf(telemetry('decode', 88, true))).toBeNull();
    expect(runningNowOf(null)).toBeNull();
  });
});
