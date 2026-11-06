// The wire shapes of a tuning recipe (T-059a): what `recipes/*.toml` states and what
// `src/product/recipes/tuning/` answers from it. The Rust half of each document is named beside
// it: `RecipeView`, `ProvenanceView`, `MeasurementView` and `RequirementView` of `view.rs`, and
// `AutoFit` and `Lowering` of `fit.rs`.
//
// The reader is tolerant the way `schemas.ts` is, and repeats its private helpers (`text`, `flag`,
// `maybe`, `list`, `word`) because that file keeps them private: a key that is missing, or `null`
// where the Rust type has no `Option`, reads as its default; a key this build does not know is
// ignored; a word of a closed set that this build does not know reads as `unknown`. A value of the
// wrong type is an error, and every reader of a recipe goes through these schemas: nothing parses
// at a call site.
//
// Two rules of the format are types here, not choices in a screen: `guaranteed` is false for every
// recipe the loader accepts, so a measurement is only ever shown as a measurement, and
// `provenance` carries the line that sits beside the values. A build a recipe needs arrives with
// its upstream fallback beside it, and `fallback_available` says whether there is one.
//
// No screen imports this module over the API: the one seam is `IbApi.recipes`, which the shell
// answers with the commands `recipes_list` and `recipes_fit` (`tauriApi.ts`, T-09Q) and the fixture
// with its own. The interface at the bottom is the shape of that slice.
import { z } from 'zod';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const flag = z
  .boolean()
  .nullish()
  .transform((value) => value ?? false);

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** A closed set of words, the way `schemas.ts` reads one: any other word is `unknown`. */
function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform(
      (value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown',
    );
}

const str = z.string();
const num = z.number();

// --- words ---------------------------------------------------------------------------------------

/** `RecipeStatus` of `types.rs`: an example of the format, or a measurement. */
export const RECIPE_STATUSES = ['example', 'measured'] as const;
/** `LayerWord` of `types.rs`: the words `gpu_layers` takes when it is not a count. */
export const LAYER_WORDS = ['all', 'auto'] as const;
/** The backend kinds a recipe may name; the loader refuses any other. */
export const RECIPE_BACKENDS = [
  'llama-cpp',
  'strata',
  'polystrata',
  'vllm',
  'freetoken',
  'ninfer',
] as const;

// --- the document a screen renders -----------------------------------------------------------------

/** `KnobView` of `view.rs`: one knob the recipe states, by the file's key and as it writes it. */
export const RecipeKnobSchema = z.object({ key: str, value: str });

/** `ProvenanceView` of `view.rs`: the whole provenance, and `line` beside the values. */
export const RecipeProvenanceSchema = z.object({
  measured_on: text,
  hardware: text,
  backend_revision: text,
  method: text,
  /** The card the measurement is for, in MiB: what auto-fit compares with. */
  vram_mib: maybe(num),
  /** How many cards the measurement used, when the recipe states it (T-09Q). */
  gpu_count: maybe(num),
  /** The system memory of the measured machine in MiB, when the recipe states it. */
  ram_mib: maybe(num),
  line: text,
});

/** `MeasurementView` of `view.rs`. `guaranteed` is false for every recipe the loader accepts. */
export const RecipeMeasurementSchema = z.object({
  kind: word(RECIPE_STATUSES),
  label: text,
  guaranteed: flag,
});

/** `RequirementView` of `view.rs`: a "needs build X" mark and the values that work upstream. */
export const RecipeRequirementSchema = z.object({
  build: text,
  reason: text,
  fallback_available: flag,
  fallback: list(RecipeKnobSchema),
  words: text,
});

/** `RecipeView` of `view.rs`: one recipe, as a window renders it. */
export const RecipeSchema = z.object({
  id: text,
  label: text,
  summary: text,
  status: word(RECIPE_STATUSES),
  /** The public model repository, `owner/name`. Never a path. */
  model: text,
  /** The artifact's name inside that repository. Never a path. */
  file: text,
  quant: text,
  backend: word(RECIPE_BACKENDS),
  build: text,
  flavour: text,
  knobs: list(RecipeKnobSchema),
  provenance: RecipeProvenanceSchema,
  measurement: RecipeMeasurementSchema,
  requires: list(RecipeRequirementSchema),
  /**
   * The size of the file in bytes (`size_bytes` of `[model]`, T-09Q): what the recipe states, and `null`
   * where it does not, which the window shows as unknown. Never estimated from the quant, and never
   * asked of the hub.
   */
  size_bytes: maybe(num),
  /**
   * The summary in German (`summary_de`, T-09Q): a window in German shows this text where the data has
   * it and `summary` where it has not.
   */
  summary_de: text,
});

// --- auto-fit --------------------------------------------------------------------------------------

/** `Lowering` of `fit.rs`: one value the fit changed, with the words that say why. */
export const RecipeLoweringSchema = z.object({
  key: text,
  from: text,
  to: text,
  why: text,
});

/** The `Knobs` struct of `types.rs`, as the document: every key a value the recipe states, or none. */
export const RecipeKnobsSchema = z.object({
  context: maybe(num),
  gpu_layers: maybe(z.union([num, z.enum(LAYER_WORDS)])),
  parallel: maybe(num),
  batch: maybe(num),
  threads: maybe(num),
  kv_cache: maybe(str),
  reasoning_budget: maybe(num),
  temperature: maybe(str),
  top_p: maybe(str),
  top_k: maybe(str),
  min_p: maybe(str),
});

/** `AutoFit` of `fit.rs`: what the recipe means on this machine. A fit, never a guarantee. */
export const RecipeFitSchema = z.object({
  /** False when the recipe states no measured card, or the machine no device memory. */
  fitted: z.boolean(),
  context: maybe(num),
  knobs: RecipeKnobsSchema,
  lowered: list(RecipeLoweringSchema),
  /** The whole reading in words, to show beside the values. */
  notes: list(str),
});

export type RecipeKnob = z.output<typeof RecipeKnobSchema>;
export type RecipeProvenance = z.output<typeof RecipeProvenanceSchema>;
export type RecipeMeasurement = z.output<typeof RecipeMeasurementSchema>;
export type RecipeRequirement = z.output<typeof RecipeRequirementSchema>;
export type RecipeKnobs = z.output<typeof RecipeKnobsSchema>;
export type Recipe = z.output<typeof RecipeSchema>;
export type RecipeLowering = z.output<typeof RecipeLoweringSchema>;
export type RecipeFit = z.output<typeof RecipeFitSchema>;

// --- the API slice a shell task registers ------------------------------------------------------------

/**
 * The recipe methods of `IbApi`, in the shape of the registration `api.ts` adds:
 *
 * ```ts
 * readonly recipes: {
 *   list(): Promise<Recipe[]>;
 *   fit(id: string): Promise<RecipeFit>;
 * };
 * ```
 *
 * `list` answers every recipe of the machine's `recipes` directory, in file-name order, validated
 * and viewed by the loader: a file the loader refuses is the daemon's error, never a silent
 * omission. `fit` is `Recipe::auto_fit` of the recipe named, against this machine's hardware. The
 * window never reads a `recipes/*.toml` file and never parses one: these two answers are the way in.
 */
export interface RecipesApi {
  list(): Promise<Recipe[]>;
  fit(id: string): Promise<RecipeFit>;
}
