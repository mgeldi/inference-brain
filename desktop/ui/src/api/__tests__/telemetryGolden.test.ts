import { describe, expect, it } from 'vitest';

import idle from '../../../../../tests/fixtures/protocol/status-idle.json';
import ready from '../../../../../tests/fixtures/protocol/status-ready.json';
import silent from '../../../../../tests/fixtures/protocol/status-vllm-gap.json';
import { loadScenario } from '../fixtureData';
import { SCENARIO_NAMES } from '../fixtureOptions';
import { StatusSchema } from '../schemas';

// T-094 against the real DTOs: the contract tests of Task 4 on the goldens that carry the
// request telemetry. The daemon's golden of an engine that reports no figures and the dashboard of
// the TUI fixtures (which the daemon's own contract test holds to its keys) are what the `notel`
// scenario must look like; the product snapshot of every scenario states what each kind declares.

const ZERO_COUNTS = {
  started: 0,
  finished: 0,
  failed: 0,
  in_flight: 0,
  usage_answers: 0,
  prompt_tokens: 0,
  completion_tokens: 0,
  started_1m: 0,
  started_10m: 0,
  started_1h: 0,
};

describe('the request telemetry of the daemon goldens', () => {
  it('reads the golden of a silent engine: no source, the declared reason, the port counted nothing yet', () => {
    const status = StatusSchema.parse(silent);
    expect(status.request_telemetry.source).toBeNull();
    expect(status.request_telemetry.gap?.code).toBe('not_read');
    expect(status.request_telemetry.gap?.reason).toMatch(/does not read this engine's request figures/);
    expect(status.request_telemetry.gateway).toEqual(ZERO_COUNTS);
  });

  it('reads the golden of an engine that reports figures: a source and no gap', () => {
    const status = StatusSchema.parse(ready);
    expect(status.request_telemetry.source).toBe('llama-cpp-metrics');
    expect(status.request_telemetry.gap).toBeNull();
  });

  it('reads the idle document of a daemon with no model as no model, no source, no gap', () => {
    const status = StatusSchema.parse(idle);
    expect(status.request_telemetry).toEqual({ model: null, source: null, gap: null, gateway: ZERO_COUNTS });
  });
});

describe('the scenarios say what those goldens say', () => {
  it('has the notel scenario say what the golden of a silent engine says, with counts the port made', async () => {
    const golden = StatusSchema.parse(silent);
    const notel = await loadScenario('notel');
    const telemetry = notel.dashboard?.status.request_telemetry;
    expect(telemetry?.source).toBeNull();
    expect(telemetry?.gap).toEqual(golden.request_telemetry.gap);
    expect(Object.keys(telemetry?.gateway ?? {}).sort()).toEqual(Object.keys(golden.request_telemetry.gateway).sort());
    expect(telemetry?.gateway.started).toBeGreaterThan(0);
    expect(telemetry?.gateway.in_flight).toBeGreaterThan(0);
  });

  it('states in every snapshot what each of the eight kinds declares: vLLM a reason, every other kind a source', async () => {
    for (const name of SCENARIO_NAMES) {
      const { product } = await loadScenario(name);
      const declared = new Map(product.support.map((entry) => [entry.backend, entry.request_telemetry]));
      expect([...declared.keys()].sort(), name).toEqual(['basalt', 'edge0', 'freetoken', 'llama-cpp', 'ninfer', 'polystrata', 'strata', 'vllm']);
      for (const [backend, telemetry] of declared) {
        if (backend === 'vllm') {
          expect(telemetry?.source, name).toBeNull();
          expect(telemetry?.gap?.code, name).toBe('not_read');
        } else {
          expect(telemetry?.source, `${name} ${backend}`).toMatch(/^[a-z-]+$/);
          expect(telemetry?.gap, `${name} ${backend}`).toBeNull();
        }
      }
    }
  });

  it('has the status of the model that runs declare what its kind declares in the snapshot', async () => {
    for (const name of SCENARIO_NAMES) {
      const { dashboard, product } = await loadScenario(name);
      const telemetry = dashboard?.status.request_telemetry;
      if (dashboard === null || telemetry === undefined || telemetry.model === null) continue;
      const kind = dashboard.models.models.find((row) => row.key === telemetry.model)?.backend_kind;
      const declared = product.support.find((entry) => entry.backend === kind)?.request_telemetry;
      expect({ source: telemetry.source, gap: telemetry.gap }, name).toEqual({ source: declared?.source, gap: declared?.gap });
    }
  });
});
