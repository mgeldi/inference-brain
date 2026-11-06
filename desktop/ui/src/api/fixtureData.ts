// Reading scenario files, and the two transformations the fixture API applies to them.
// Fixture-only: nothing here is in the production bundle.
import { DashboardSchema, ScenarioSchema } from './schemas';
import type { ScenarioName } from './fixtureOptions';
import type { Dashboard } from './types';
import type { z } from 'zod';

export type Scenario = z.output<typeof ScenarioSchema>;

/** Where a scenario comes from; tests pass their own. */
export type ScenarioSource = (name: ScenarioName) => Promise<Scenario>;

const FILES = import.meta.glob<unknown>('./scenarios/*.json', { import: 'default' });

/** Reads `scenarios/<name>.json` and parses it; a file that does not parse stops the page. */
export const loadScenario: ScenarioSource = async (name) => {
  const load = FILES[`./scenarios/${name}.json`];
  if (load === undefined) throw new Error(`no scenario file for ${name}`);
  return ScenarioSchema.parse(await load());
};

/** The scenario file names the build holds, as the glob sees them. */
export function scenarioFileNames(): string[] {
  return Object.keys(FILES).map((path) => path.replace(/^\.\/scenarios\//, '').replace(/\.json$/, '')).sort();
}

const EPOCH_FLOOR = 10 ** 12;

/**
 * `value` with every epoch-millisecond field (`*_ms`, an integer above 10^12) moved by `offset`.
 * The scenarios carry a fixed clock; moving it so that `sampled_at_ms` is now keeps "last used",
 * "since" and the age of an event honest. The same rule as the fake daemon's.
 */
export function shiftEpoch<T>(value: T, offset: number): T {
  if (Array.isArray(value)) return value.map((item: unknown) => shiftEpoch(item, offset)) as T;
  if (typeof value !== 'object' || value === null) return value;
  const moved: Record<string, unknown> = {};
  for (const [key, item] of Object.entries(value)) {
    const isEpoch = key.endsWith('_ms') && typeof item === 'number' && Number.isInteger(item) && item > EPOCH_FLOOR;
    moved[key] = isEpoch ? item + offset : shiftEpoch(item, offset);
  }
  return moved as T;
}

/**
 * The dashboard of a canned state with `model` as the model it is about: every mention of the
 * model it names (its key in status, runtime, events, telemetry) is replaced, and the catalog
 * rows are left as they are. Fixture-only logic.
 */
export function retarget(dashboard: Dashboard, model: string): Dashboard {
  const from = dashboard.status.model;
  if (from === null || from === model) return dashboard;
  const { models, ...rest } = dashboard;
  const moved: unknown = JSON.parse(JSON.stringify(rest).replaceAll(from, model));
  return DashboardSchema.parse({ ...(moved as object), models });
}
