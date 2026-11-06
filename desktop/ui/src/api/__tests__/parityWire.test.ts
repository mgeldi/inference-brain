import { describe, expect, it } from 'vitest';

import { NO_PROBE, readProbe, runEnd } from '../contextProbe';
import { EventsSchema, StatusSchema, TelemetryHistorySchema } from '../schemas';
import { lastAnswer } from '../../screens/settings/model';
import parity from '../wire/parity.json';

// `wire/parity.json` is written by the daemon's own types (`desktop::parity_tests` in Rust: the
// `ContextProbeStatusDto`, a `StatusDto` with a lease, the `EventsDto` with two hook answers and the
// `TelemetryRing` with twelve samples) and compared with them there. These readers are the
// window's: what each parses out of it is what the screen shows, so a key the daemon renamed turns
// the screen's fact into a default here instead of silently in the window.

interface Wire {
  readonly context_probe: unknown;
  readonly status_lent: unknown;
  readonly hook_events: unknown;
  readonly history: unknown;
  readonly history_unreported: unknown;
}

function wire(): Wire {
  return parity;
}

describe('the context probe the daemon reports', () => {
  it('is read into a probe that runs, an estimate and a finished run, with no word read as unknown', () => {
    const state = readProbe(wire().context_probe as Parameters<typeof readProbe>[0]);

    expect(state).not.toEqual(NO_PROBE);
    expect(state.active).toMatchObject({ model: 'first-model', profile: 'quick', status: 'running', current_context: 131_072, completed_cases: 2, ok_cases: 1, failed_cases: 1, last_case_status: 'load_failed' });
    expect(state.estimate).toMatchObject({ estimated_context: 217_088, metadata_context: 262_144, confidence: 'metadata', safety_margin_mib: 1024 });
    expect(state.result).toMatchObject({ recommended_context: 217_088, can_apply: true, profile: 'quick' });
    expect(state.result?.rows[0]).toMatchObject({ requested_context: 217_088, status: 'ok', decode_tps: 61.4 });
    expect(runEnd(state.result?.status ?? '')).toEqual({ kind: 'completed' });
  });
});

describe('the lease the daemon reports', () => {
  it('names the holder, since when, and the model that resumes', () => {
    const status = StatusSchema.parse(wire().status_lent);

    expect(status.lease.holders).toEqual([{ id: 'lease-1', holder: 'render-job', pid: 4242, reason: 'rendering', since_ms: 1_700_000_000_000 }]);
    expect(status.lease.resume).toMatchObject({ model: 'first-model', need_mib: 19_000, free_mib: 2000 });
  });
});

describe('the pre-start hooks the daemon logs', () => {
  it('give each hook its last answer in the words the Settings table reads', () => {
    const { events } = EventsSchema.parse(wire().hook_events);

    expect(lastAnswer('voice-assistant', events)).toEqual({ kind: 'released', status: 200, at: 1_700_000_000_000 });
    expect(lastAnswer('image-unload', events)).toEqual({ kind: 'timedOut', at: 1_700_000_100_000 });
    expect(lastAnswer('never-called', events)).toBeNull();
  });
});

describe('the power the daemon samples', () => {
  // The energy of a period is the ledger's (`GET /energy/history`, `energy.test.ts`); the hour of
  // samples only draws the speed chart now, and still carries the board's power and counter as fields.
  it('is the board\'s power and counter, one pair per sample, as the driver reported them', () => {
    const history = TelemetryHistorySchema.parse(wire().history);

    expect(history.samples.length).toBeGreaterThan(1);
    expect(history.samples.every((sample) => sample.power_w === 312)).toBe(true);
    const counters = history.samples.map((sample) => sample.energy_mj);
    expect(counters.every((counter) => counter !== null)).toBe(true);
    expect(counters).toEqual([...counters].sort((a, b) => (a ?? 0) - (b ?? 0)));
  });

  it('is unknown, not zero, when the board reports neither power nor a counter', () => {
    const history = TelemetryHistorySchema.parse(wire().history_unreported);

    expect(history.samples.length).toBeGreaterThan(1);
    expect(history.samples.every((sample) => sample.power_w === null && sample.energy_mj === null)).toBe(true);
  });
});
