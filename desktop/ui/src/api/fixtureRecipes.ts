// The recipes of the fixture build: six invented suggestions in the wire shape of `recipes.ts`, and
// the fit each would get on the scenario's card. FIXTURE-ONLY: nothing here is in the production
// bundle. The models, the repositories and every number are invented, and no recipe is a
// guarantee (`measurement.guaranteed` is false for all of them, as the loader makes it). What the
// fit says is what `Recipe::auto_fit` would say for the case the recipe is written to show: a card
// as large as the measured one, a smaller one, a model that does not fit it, a build that exists
// only as a fork.
import { RecipeFitSchema, RecipeSchema, type Recipe, type RecipeFit } from './recipes';

const MEASURED_ON = '2026-10-12';
const HARDWARE = 'one 32 GB GPU and 64 GiB of system memory';
const BACKEND = 'llama.cpp b6871';
const METHOD = 'A fixed prompt of 2,000 tokens, three runs, the median reply speed.';

function provenance(vramMib: number, ramMib: number, hardware: string): Recipe['provenance'] {
  return {
    measured_on: MEASURED_ON,
    hardware,
    backend_revision: BACKEND,
    method: METHOD,
    vram_mib: vramMib,
    // The machine as numbers (T-09Q): a window words it in its own language and keeps `hardware` for
    // a recipe that states no numbers.
    gpu_count: 1,
    ram_mib: ramMib,
    line: `${MEASURED_ON} · ${hardware} · ${BACKEND}`,
  };
}

interface Draft {
  readonly id: string;
  readonly label: string;
  readonly summary: string;
  readonly model: string;
  readonly file: string;
  readonly quant: string;
  readonly context: number;
  readonly status?: 'example' | 'measured';
  readonly vramMib?: number;
  readonly hardware?: string;
  /** The system memory of the measured machine in MiB (`ram_mib`). */
  readonly ramMib?: number;
  readonly requires?: Recipe['requires'];
  /** The file's size in bytes (`size_bytes` of the recipe's `[model]` table). */
  readonly bytes: number;
  /** The summary in German (`summary_de` of the recipe file). */
  readonly summaryDe: string;
  /** The knobs beyond the memory and the placement, as the file writes them. */
  readonly extra?: readonly { readonly key: string; readonly value: string }[];
}

function recipe(draft: Draft): Recipe {
  const status = draft.status ?? 'measured';
  return RecipeSchema.parse({
    id: draft.id,
    label: draft.label,
    summary: draft.summary,
    status,
    model: draft.model,
    file: draft.file,
    quant: draft.quant,
    backend: 'llama-cpp',
    build: 'b6871',
    flavour: 'cuda',
    knobs: [
      { key: 'context', value: String(draft.context) },
      { key: 'gpu_layers', value: 'all' },
      ...(draft.extra ?? []),
    ],
    provenance: provenance(draft.vramMib ?? 32768, draft.ramMib ?? 65536, draft.hardware ?? HARDWARE),
    measurement: {
      kind: status,
      label: status === 'measured' ? 'Measured on the hardware above, not guaranteed' : 'An example of the format, not measured',
      guaranteed: false,
    },
    requires: draft.requires ?? [],
    size_bytes: draft.bytes,
    summary_de: draft.summaryDe,
  });
}

/** The order is the curation: the first measured recipe that fits as written is the one recommended. */
export const FIXTURE_RECIPES: readonly Recipe[] = [
  recipe({
    id: 'aster-35b-a3b-balanced',
    label: 'Aster 35B-A3B',
    summary: 'A good all-rounder: writes, summarises, reads images. Fast, because only part of it computes at a time.',
    summaryDe: 'Ein guter Allrounder: schreibt, fasst zusammen, liest Bilder. Schnell, weil immer nur ein Teil rechnet.',
    model: 'acme-labs/Aster-35B-A3B-GGUF',
    file: 'aster-35b-a3b.gguf',
    quant: 'Q4_K_XL',
    context: 131072,
    bytes: 22_978_075_034,
    extra: [
      { key: 'parallel', value: '1' },
      { key: 'kv_cache', value: 'q8_0' },
      { key: 'batch', value: '2048' },
      { key: 'threads', value: '12' },
    ],
  }),
  recipe({
    id: 'borealis-27b-chat',
    label: 'Borealis 27B',
    summary: 'Careful and good in German, reads images. A little slower than Aster.',
    summaryDe: 'Sorgfältig und gut in Deutsch, liest Bilder. Etwas langsamer als Aster.',
    model: 'acme-labs/borealis-27b-it-GGUF',
    file: 'borealis-27b.gguf',
    quant: 'Q4_K_M',
    context: 131072,
    vramMib: 49152,
    hardware: 'one 48 GB GPU and 96 GiB of system memory',
    ramMib: 98304,
    bytes: 17_716_740_096,
    extra: [
      { key: 'parallel', value: '2' },
      { key: 'kv_cache', value: 'q8_0' },
    ],
  }),
  recipe({
    id: 'cedar-14b-fast',
    label: 'Cedar 14B',
    summary: 'Small and quick. Leaves room on the GPU for other programs.',
    summaryDe: 'Klein und schnell. Lässt der GPU Platz für andere Programme.',
    model: 'acme-labs/Cedar-14B-GGUF',
    file: 'cedar-14b.gguf',
    quant: 'Q5_K_M',
    context: 65536,
    bytes: 10_523_377_664,
    extra: [
      { key: 'kv_cache', value: 'q8_0' },
      { key: 'temperature', value: '0.7' },
      { key: 'top_p', value: '0.9' },
    ],
  }),
  recipe({
    id: 'halo-e4b-small',
    label: 'Halo E4B',
    summary: 'The smallest to try first. Runs on a modest card.',
    summaryDe: 'Das kleinste zum Ausprobieren. Läuft auf einer bescheidenen Karte.',
    model: 'acme-labs/halo-e4b-it-GGUF',
    file: 'halo-e4b.gguf',
    quant: 'Q8_0',
    context: 32768,
    status: 'example',
    bytes: 4_402_341_478,
  }),
  recipe({
    id: 'dune-scout-17b',
    label: 'Dune Scout 17B-16E',
    summary: 'A lot of knowledge, but noticeably slower because part of it sits in system memory.',
    summaryDe: 'Viel Wissen, aber spürbar langsamer, weil ein Teil im Arbeitsspeicher liegt.',
    model: 'acme-labs/Dune-Scout-17B-16E-Instruct-GGUF',
    file: 'dune-scout-17b.gguf',
    quant: 'Q4_K_M',
    context: 65536,
    bytes: 70_222_715_290,
    extra: [{ key: 'kv_cache', value: 'q8_0' }],
  }),
  recipe({
    id: 'fjord-120b',
    label: 'Fjord 120B',
    summary: 'Best chosen later: the download takes over an hour and it needs the turboquant build.',
    summaryDe: 'Besser später: Der Download dauert über eine Stunde, und es braucht den Build turboquant.',
    model: 'acme-labs/fjord-120b-GGUF',
    file: 'fjord-120b.gguf',
    quant: 'MXFP4',
    context: 32768,
    bytes: 68_075_231_642,
    extra: [{ key: 'kv_cache', value: 'turbo3' }],
    requires: [
      {
        build: 'turboquant',
        reason: 'The cache precision turbo3 exists only in the turboquant build.',
        fallback_available: true,
        fallback: [{ key: 'kv_cache', value: 'q8_0' }],
        words: 'Needs the turboquant build. The upstream build runs it with a q8_0 cache instead.',
      },
    ],
  }),
  recipe({
    id: 'gale-code-24b-long',
    label: 'Gale Code 24B',
    summary: 'Tuned for long code files. The cache precision turbo3 keeps the memory small; it needs the turboquant build.',
    summaryDe: 'Für lange Code-Dateien abgestimmt. Die Cache-Genauigkeit turbo3 hält das Gedächtnis klein; sie braucht den Build turboquant.',
    model: 'acme-labs/Gale-Code-24B-GGUF',
    file: 'gale-code-24b.gguf',
    quant: 'Q5_K_M',
    context: 98304,
    bytes: 17_179_869_184,
    extra: [
      { key: 'parallel', value: '1' },
      { key: 'kv_cache', value: 'turbo3' },
    ],
    requires: [
      {
        build: 'turboquant',
        reason: 'The cache precision turbo3 exists only in the turboquant build.',
        fallback_available: true,
        fallback: [
          { key: 'kv_cache', value: 'q4_0' },
          { key: 'context', value: '65536' },
        ],
        words: 'Needs the turboquant build. The upstream build runs it with a q4_0 cache and a smaller memory instead.',
      },
    ],
  }),
];

const NO_KNOBS = {
  context: null,
  gpu_layers: null,
  parallel: null,
  batch: null,
  threads: null,
  kv_cache: null,
  reasoning_budget: null,
  temperature: null,
  top_p: null,
  top_k: null,
  min_p: null,
};

/** The typed knobs of `id`'s recipe with the lowerings written in: what `Recipe::auto_fit` would put in `knobs`. */
function fittedKnobs(id: string, lowered: readonly { key: string; to: string }[]): Record<string, number | string | null> {
  const counted = ['context', 'gpu_layers', 'parallel', 'batch', 'threads', 'reasoning_budget'];
  const typed: Record<string, number | string | null> = { ...NO_KNOBS };
  const stated = FIXTURE_RECIPES.find((candidate) => candidate.id === id)?.knobs ?? [];
  for (const { key, value } of [...stated, ...lowered.map((lowering) => ({ key: lowering.key, value: lowering.to }))]) {
    typed[key] = counted.includes(key) && !Number.isNaN(Number(value)) ? Number(value) : value;
  }
  return typed;
}

function fit(id: string, context: number, lowered: readonly { key: string; from: string; to: string; why: string }[], notes: readonly string[]): RecipeFit {
  return RecipeFitSchema.parse({
    fitted: true,
    context,
    knobs: { ...fittedKnobs(id, lowered), context },
    lowered,
    notes,
  });
}

const AS_MEASURED = 'This PC has the card the recipe was measured on.';

/** What the library would say for each recipe of `FIXTURE_RECIPES`, on the scenario's 32 GB card. */
export function fixtureFit(id: string): RecipeFit {
  switch (id) {
    case 'borealis-27b-chat':
      return fit(
        id,
        65536,
        [{ key: 'context', from: '131072', to: '65536', why: 'The card is smaller than the one the recipe was measured on, so the memory is lowered to fit.' }],
        ['Measured on a 48 GB card; this card has less, so the memory is lowered.'],
      );
    case 'dune-scout-17b':
      return fit(
        id,
        65536,
        [{ key: 'gpu_layers', from: 'all', to: 'auto', why: 'The weights are larger than the card; the rest stays in system memory.' }],
        ['The weights are larger than the card, so part of them stays in system memory and replies are slower.'],
      );
    case 'fjord-120b':
      return fit(
        id,
        32768,
        [{ key: 'gpu_layers', from: 'all', to: 'auto', why: 'The weights are larger than the card; the rest stays in system memory.' }],
        ['The weights are much larger than the card, so most of them stay in system memory and replies are slow.'],
      );
    case 'gale-code-24b-long':
      return fit(id, 98304, [], [AS_MEASURED]);
    case 'aster-35b-a3b-balanced':
    case 'cedar-14b-fast':
    case 'halo-e4b-small':
      return fit(id, id === 'aster-35b-a3b-balanced' ? 131072 : id === 'cedar-14b-fast' ? 65536 : 32768, [], [AS_MEASURED]);
    default:
      return RecipeFitSchema.parse({ fitted: false, context: null, knobs: NO_KNOBS, lowered: [], notes: ['No recipe has this name.'] });
  }
}
