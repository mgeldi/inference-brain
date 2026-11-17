import { describe, expect, it } from 'vitest';

import { liveTick, type Raw } from '../../api/__tests__/liveTick';
import { DashboardEventSchema, GpuSchema, HostSchema } from '../../api/schemas';
import ready from '../../api/scenarios/ready.json';
import manyModels from '../../api/scenarios/many-models.json';
import { INITIAL_STATE, reduce, type AppState } from '../store';

// The parts a dashboard is read in, against what a live daemon moves between two polls
// (`liveTick`: the leaves measured on a scratch daemon). A part that is a new object at every poll
// renders everything that reads it at every poll, and `status` was one for as long as the schema
// read `hibernation.idle_ms`, which the daemon rebuilds from its clock at every read and no screen
// shows. The fixtures moved the clock alone, so the saving the store makes held against them and
// against nothing else; these tests feed the store what the daemon sends.

const raw = (scenario: { dashboard: unknown }): Raw => structuredClone(scenario.dashboard) as Raw;

/** What the page does with one poll: the schema of the event, then the store. */
function heard(state: AppState, document: Raw): AppState {
  return reduce(state, { kind: 'dashboard', dashboard: DashboardEventSchema.parse(document) });
}

describe('a poll of a live daemon changes what is read from it and nothing else', () => {
  for (const [name, scenario] of [['ready', ready], ['many-models', manyModels]] as const) {
    it(`leaves every part but the host and the clock the same object, ten polls running (${name})`, () => {
      let state = heard(INITIAL_STATE, raw(scenario));
      const first = state.dashboard;
      expect(first).not.toBeNull();

      for (let index = 1; index <= 10; index += 1) {
        state = heard(state, liveTick(raw(scenario), index));
        const held = state.dashboard;
        if (held === null || first === null) throw new Error('a dashboard is held');
        expect(held.sampled_at_ms, 'the clock moves').not.toBe(first.sampled_at_ms);
        expect(held.host, 'the host\'s memory in use is a figure the sidebar shows').not.toBe(first.host);
        for (const part of ['status', 'models', 'runtime', 'events', 'telemetry', 'gpu', 'fit_machine', 'energy', 'context_probe', 'configuration', 'transition'] as const) {
          expect(held[part], part).toBe(first[part]);
        }
      }
    });
  }

  it('drops the leaves no screen reads at the edge, and keeps the fact that the board has an energy counter', () => {
    const board = GpuSchema.parse({ available: true, power_draw_w: 12, graphics_clock_mhz: 400, energy_mj: 99, memory_used_mib: 5 });
    expect(board).not.toHaveProperty('power_draw_w');
    expect(board).not.toHaveProperty('graphics_clock_mhz');
    expect(board).not.toHaveProperty('energy_mj');
    expect(board).toMatchObject({ available: true, has_energy_counter: true, memory_used_mib: 5 });
    expect(GpuSchema.parse({ available: true })).toMatchObject({ has_energy_counter: false });
    expect(GpuSchema.parse({ available: true, energy_mj: null })).toMatchObject({ has_energy_counter: false });
    // a document that has been through the edge keeps its fact when it goes through again
    expect(GpuSchema.parse(board)).toEqual(board);
    expect(GpuSchema.parse({ available: true })).toEqual(GpuSchema.parse(GpuSchema.parse({ available: true })));
    expect(HostSchema.parse({ cpu_power_w: 9, cpu_source: 'hwmon', memory_total_mib: 10, memory_used_mib: 4 })).toEqual({ memory_total_mib: 10, memory_used_mib: 4 });
    expect(DashboardEventSchema.parse(raw(ready))).not.toHaveProperty('revision');
  });
});
