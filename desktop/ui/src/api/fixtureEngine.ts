// A row of any engine for the fixture build: the scenario's model, made an engine of the page's
// choosing (`?engine=vllm`, `ninfer`, `freetoken`, `polystrata`, `edge0` or `basalt`), with the knobs that
// engine declares as the library's preview lists them. FIXTURE-ONLY: nothing here is in the production
// bundle (the dist audit finds no trace of it), and every row it describes is synthetic.
//
// The knobs are not written here: `wire/engine-previews.json` is what the library answers for one
// row of every engine (`desktop::engine_previews_wire_tests` compares it with the library and
// regenerates it), so a control of this page is greyed out exactly where the real page's is, and the
// memory the model's own header states bounds the slider as it does there. `?engine=strata` is
// `fixtureStrata.ts`'s, which also models the row's arguments.
import type { Known } from './fixtureExpert';
import type { ModelRow, ProductSnapshot, Dashboard } from './types';
import { ProfilePreviewSchema, type ProfilePreview } from './preview';
import wire from './wire/engine-previews.json';

/** The engines this fixture row can be (llama.cpp is the scenario's own, Strata has its own fixture). */
export const FIXTURE_ENGINES = ['vllm', 'ninfer', 'freetoken', 'polystrata', 'edge0', 'basalt'] as const;
export type FixtureEngine = (typeof FIXTURE_ENGINES)[number];

/** What the page calls each engine on its row. */
const LABELS: Readonly<Record<FixtureEngine, string>> = {
  vllm: 'vLLM',
  ninfer: 'NInfer',
  freetoken: 'FreeToken',
  polystrata: 'PolyStrata',
  edge0: 'Edge0',
  basalt: 'Basalt',
};

/** The engine the page asked for, if it asked for one of these. */
export function engineModeOf(search: string): FixtureEngine | null {
  const asked = new URLSearchParams(search).get('engine');
  return FIXTURE_ENGINES.find((engine) => engine === asked) ?? null;
}

/** The words of the command for the profile's words, where an engine spells them otherwise (the library's own table). */
const WORDS: Readonly<Partial<Record<FixtureEngine, Readonly<Record<string, Readonly<Record<string, string>>>>>>> = {
  edge0: { 'reasoning.mode': { off: 'none', xhigh: 'high' } },
  polystrata: { 'reasoning.mode': { off: 'none' } },
  vllm: { 'reasoning.mode': { on: '{"enable_thinking": true}', off: '{"enable_thinking": false}' } },
};

function previewOf(engine: FixtureEngine) {
  return ProfilePreviewSchema.parse((wire.engines as Record<string, unknown>)[engine]);
}

/** The knobs `engine` declares, as the table the fixture's Expert view reads. */
export function engineKnobs(engine: FixtureEngine): readonly Known[] {
  const spelled = WORDS[engine] ?? {};
  return previewOf(engine).knobs.map((knob) => ({
    name: knob.name,
    knob: knob.knob,
    takes: knob.takes,
    fields: knob.fields,
    flags: [],
    ...(spelled[knob.name] === undefined ? {} : { words: spelled[knob.name] }),
    ...(knob.follows_memory === true ? { bound: 'within' as const } : {}),
  }));
}

/** The most memory the header of the model states, as the library read it for the row of `engine`. */
export function engineCeiling(engine: FixtureEngine): ProfilePreview['max_context'] {
  return previewOf(engine).max_context;
}

/** The memory of the row the library previewed. */
function memoryOf(engine: FixtureEngine): number {
  const value = previewOf(engine).knobs.find((knob) => knob.name === 'context_per_slot')?.value;
  return Number(value ?? 8192);
}

/**
 * `row` as a row of `engine`: it thinks, and its engine is what the page says. PolyStrata reads no
 * images; an Edge0 row reads what the scenario's row does (images off), its reader being the helper
 * program that runs on the processor (`fixtureVision.ts` draws the switch).
 */
export function asEngineRow(row: ModelRow, engine: FixtureEngine): ModelRow {
  return {
    ...row,
    vision: engine === 'polystrata' ? false : row.vision,
    engine_family: engine,
    backend: LABELS[engine],
    backend_kind: engine,
    context: memoryOf(engine),
    capabilities: ['coding', 'reasoning'],
  };
}

/** The dashboard whose model `key` is a row of the engine the page asked for. */
export function withEngineRow(dashboard: Dashboard, key: string | null, engine: FixtureEngine | null): Dashboard {
  if (engine === null || key === null) return dashboard;
  const models = dashboard.models.models.map((row) => (row.key === key ? asEngineRow(row, engine) : row));
  return { ...dashboard, models: { ...dashboard.models, models } };
}

/** The catalog whose row `key` is a row of that engine, with no raw argument and a typed profile of nothing. */
export function withEngineCatalog(product: ProductSnapshot, key: string | null, engine: FixtureEngine | null): ProductSnapshot {
  if (engine === null || key === null) return product;
  const models = product.catalog.models.map((row) => {
    if (row.key !== key) return row;
    const context = memoryOf(engine);
    return { ...row, context, fields: { ...row.fields, backend: engine, backend_kind: engine, args: [], profile: {} } };
  });
  return { ...product, catalog: { ...product.catalog, models } };
}
