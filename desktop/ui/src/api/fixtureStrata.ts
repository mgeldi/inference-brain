// A Strata row for the fixture build: the scenario's model, made an engine of the Strata family, with
// the knobs that engine declares as the library's preview lists them (`desktop::preview_strata_tests`
// pins the real ones). FIXTURE-ONLY: nothing here is in the production bundle (the dist audit finds
// no trace of it), and every row it describes is synthetic.
//
// What makes the engine worth a fixture of its own: its memory is the adapter's option, so the
// memory slider is a real knob with no flag of the row's to be held by; its thinking is a level
// (`--reasoning-effort`) and not a mode with a budget; its picture reader is a flag of the row's
// arguments that has no place in the typed profile. `?engine=strata` is the row as a catalog has it
// (the reader and a level in the arguments); `?engine=strata-bare` is one that states neither.
import type { Known } from './fixtureExpert';
import { ROPE_KNOBS } from './fixtureRope';
import type { Dashboard, ModelRow, ProductSnapshot } from './types';

export type StrataMode = 'set' | 'bare' | 'nomemory';

/**
 * The fixture switch: `?engine=strata` is a row with its arguments set, `?engine=strata-bare` one
 * without, and `?engine=strata-nomemory` one whose engine declares no memory setting (what the owner's
 * window said of Strata before md1): the slider cannot move and still shows the row's memory.
 */
export function strataModeOf(search: string): StrataMode | null {
  const asked = new URLSearchParams(search).get('engine');
  if (asked === 'strata') return 'set';
  if (asked === 'strata-bare') return 'bare';
  return asked === 'strata-nomemory' ? 'nomemory' : null;
}

/** The knobs the engine declares in `mode`: all of them, but for a memory the engine does not offer. */
export function strataKnobs(mode: StrataMode | null | undefined): readonly Known[] {
  return mode === 'nomemory' ? STRATA.filter((known) => known.name !== 'context_per_slot') : STRATA;
}

/** The arguments of a row that states its picture reader and its thinking level. */
const SET_ARGS: readonly string[] = ['--vision', '--image-max-tokens', '1024', '--vram-reserve-mib', '700', '--reasoning-effort', 'xhigh'];

/** The engine's knobs as the preview lists them for the Simple view and the few the Expert view lists beside them. */
export const STRATA: readonly Known[] = [
  { name: 'context_per_slot', knob: 'slots', takes: 'a whole number from 1 to 4294967295', flags: ['--max-context'], first: true, fields: ['ceiling'], held: true },
  { name: 'slots', knob: 'slots', takes: 'a whole number from 0 to 8', flags: ['--batch', '--slots'], fields: ['count'], held: true },
  { name: 'kv', knob: 'kv', takes: 'one of `int8`', flags: ['--kv'], fields: ['dtype'], held: true },
  { name: 'speculative.depth', knob: 'speculative', takes: 'a whole number from 0 to 4294967295', flags: ['--spec'], fields: ['draft_tokens'], held: true },
  {
    name: 'reasoning.mode',
    knob: 'reasoning',
    takes: 'one of `none`, `low`, `medium`, `high`, `xhigh`',
    flags: ['--reasoning-effort'],
    fields: ['effort'],
    words: { off: 'none' },
    held: true,
  },
  { name: 'sampling.temperature', knob: 'sampling', takes: 'a decimal number from 0 to 2', flags: ['--temperature'], fields: ['temperature'], held: true },
  {
    name: 'max_output_tokens',
    knob: 'max_output_tokens',
    takes: 'a whole number of at least 1 and below the context',
    flags: ['--default-max-tokens'],
    fields: ['tokens'],
    held: true,
    bound: 'below',
  },
  {
    name: 'kv_resident',
    knob: 'kv',
    takes: 'a whole number of at least 1 and at most the context',
    flags: ['--kv-resident'],
    fields: ['resident_tokens'],
    held: true,
    bound: 'within',
  },
  ...ROPE_KNOBS,
  {
    name: 'enabled',
    knob: 'vision',
    takes: 'no value',
    flags: ['--vision'],
    fields: ['enabled'],
    standing: true,
    reason: '`enabled` has no place in the typed profile',
    refusal: { code: 'no_typed_form', field: 'enabled' },
  },
];

/** `row` as a Strata row of 256K that thinks and reads images (`reads`, when its arguments state `--vision`): the shape of a row of the owner's catalog, without its name. */
export function asStrataRow(row: ModelRow, reads = true): ModelRow {
  return {
    ...row,
    vision: reads,
    engine_family: 'strata',
    backend: 'Strata',
    backend_kind: 'strata',
    context: 262_144,
    capabilities: ['coding', 'reasoning', 'vision'],
  };
}

/** The dashboard whose model `key` is a Strata row, when the page asked for one. */
export function withStrataRow(dashboard: Dashboard, key: string | null, mode: StrataMode | null): Dashboard {
  if (mode === null || key === null) return dashboard;
  const models = dashboard.models.models.map((row) => (row.key === key ? asStrataRow(row, mode !== 'bare') : row));
  return { ...dashboard, models: { ...dashboard.models, models } };
}

/** The catalog whose row `key` is a Strata row with the arguments the page asked for. */
export function withStrataCatalog(product: ProductSnapshot, key: string | null, mode: StrataMode | null): ProductSnapshot {
  if (mode === null || key === null) return product;
  const models = product.catalog.models.map((row) => {
    if (row.key !== key) return row;
    const args = mode === 'bare' ? [] : [...SET_ARGS];
    // The two figures the memory bounds are the profile's, as a migrated catalog has them.
    const profile = { max_output_tokens: 131_072, kv_resident: 32_768 };
    return { ...row, context: 262_144, fields: { ...row.fields, backend: 'strata', backend_kind: 'strata', args, profile } };
  });
  return { ...product, catalog: { ...product.catalog, models } };
}
