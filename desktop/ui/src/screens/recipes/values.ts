// What a recipe says as values, and what applying it would stage. Pure and wordless: a screen puts
// words to it (`words.ts`) and a test reads it over synthetic recipes.
//
// A recipe's values are, in this order: what the file states; with the lowerings of the fit written
// in when the library worked one out for this PC (`RecipeFit.lowered`); with the upstream values
// written over them when the person asks for the build that exists everywhere (`requires[].fallback`).
// The window never works a number out: it reads `lowered` and the fallback table the library gives.
//
// Applying a recipe stages typed edits of the profile and nothing else. The model page then asks
// the library for the preview of them, shows the consequence, and saves through its own bar like any
// other edit. A value the page cannot stage is listed with the reason, never silently dropped.
import type { ProfileFacts } from '../../api/expert';
import type { KnobEdit, ProfilePreview } from '../../api/preview';
import type { Recipe, RecipeFit } from '../../api/recipes';
import { plain } from '../model-detail/choices';
import { FIRST_LAYERS, X, kvEdits, placementEdits } from '../model-detail/expert/profile';
import { KNOB, availability, valueOf } from '../model-detail/knobs';

/** Where a value of the recipe comes from. */
export type Origin =
  /** The file states it. */
  | 'recipe'
  /** The fit lowered it for this PC; `was` is the file's value. */
  | 'fitted'
  /** The upstream fallback states it; `was` is the measured value (empty when the file had none). */
  | 'upstream';

export interface Value {
  readonly key: string;
  readonly value: string;
  readonly origin: Origin;
  readonly was: string | null;
}

/** The first build a recipe needs, and whether the library gives values for the standard build. */
export function needOf(recipe: Recipe): { readonly build: string; readonly fallback: boolean } | null {
  const need = recipe.requires[0];
  return need === undefined ? null : { build: need.build, fallback: need.fallback_available };
}

/** The values of `recipe` as they would apply: fitted when `fit` says so, upstream when asked and available. */
export function valuesOf(recipe: Recipe, fit: RecipeFit | null, upstream: boolean): readonly Value[] {
  const values = new Map<string, Value>(recipe.knobs.map((knob) => [knob.key, { key: knob.key, value: knob.value, origin: 'recipe', was: null }]));
  if (fit?.fitted === true) {
    for (const lowering of fit.lowered) {
      if (values.has(lowering.key)) values.set(lowering.key, { key: lowering.key, value: lowering.to, origin: 'fitted', was: lowering.from });
    }
  }
  const need = recipe.requires[0];
  if (upstream && need?.fallback_available === true) {
    for (const knob of need.fallback) {
      const before = values.get(knob.key);
      values.set(knob.key, { key: knob.key, value: knob.value, origin: 'upstream', was: before?.value ?? null });
    }
  }
  return [...values.values()];
}

/** The values the fit lowered, for the sentence that says the recipe was adjusted. */
export function loweredOf(values: readonly Value[]): readonly Value[] {
  return values.filter((value) => value.origin === 'fitted');
}

// --- what applying stages --------------------------------------------------------------------------

/** Why a value is not staged, or that it is (or needs no staging). */
export type Status =
  /** Staging it changes the page. */
  | 'change'
  /** The page already has it. */
  | 'same'
  /**
   * A raw argument of the row states the setting too, with another value. Staging the typed value
   * replaces it: the page's own one-time change of the arguments asks before it is saved.
   */
  | 'raw'
  /** The engine refuses a typed edit; the library's sentence is in `detail`. */
  | 'locked'
  /** The engine declares no such setting. */
  | 'absent'
  /** The profile has no typed setting of this name (batch, threads). */
  | 'unmapped'
  /** The value exists only in a build the engine does not have. */
  | 'build';

export interface Plan {
  readonly value: Value;
  readonly status: Status;
  /** The typed edits that state it; empty unless `status` is `change` or `raw`. */
  readonly edits: readonly KnobEdit[];
  /** The library's own words for a lock, the raw option for `raw`, or the build for `build`. */
  readonly detail: string;
  /** What the saved profile has now, as it reports it; `null` where it says nothing. */
  readonly now: string | null;
}

const WHOLE = /^\d+$/;

/** The typed field a knob of the recipe is saved in (the field whose gate and value are read), and the edits that state it. */
interface Typed {
  readonly field: string;
  readonly edits: readonly KnobEdit[];
}

function placementOfValue(value: string): Typed {
  if (value === 'auto') return { field: X.gpuLayers, edits: placementEdits('fit', FIRST_LAYERS) };
  if (value === 'all') return { field: X.gpuLayers, edits: placementEdits('gpu', FIRST_LAYERS) };
  if (WHOLE.test(value)) return { field: X.gpuLayers, edits: placementEdits('layers', Number(value)) };
  return {
    field: X.gpuLayers,
    edits: [
      { field: KNOB.placementMode, value: 'manual' },
      { field: X.gpuLayers, value },
    ],
  };
}

/** The typed field and the edits of one knob of the recipe, or `null` for a knob the profile has no setting for. */
export function typedOf(key: string, value: string, preview: ProfilePreview | null): Typed | null {
  switch (key) {
    case 'context':
      return { field: KNOB.context, edits: [{ field: KNOB.context, value }] };
    case 'gpu_layers':
      return placementOfValue(value);
    case 'parallel':
      return { field: X.slots, edits: [{ field: X.slots, value }] };
    case 'kv_cache': {
      const edits = kvEdits(preview, value);
      return { field: edits[0]?.field ?? KNOB.kvK, edits };
    }
    case 'reasoning_budget':
      return { field: KNOB.reasoningBudget, edits: [{ field: KNOB.reasoningBudget, value }] };
    case 'temperature':
      return { field: X.temperature, edits: [{ field: X.temperature, value }] };
    case 'top_p':
      return { field: X.topP, edits: [{ field: X.topP, value }] };
    case 'top_k':
      return { field: X.topK, edits: [{ field: X.topK, value }] };
    case 'min_p':
      return { field: X.minP, edits: [{ field: X.minP, value }] };
    default:
      return null;
  }
}

/** What the saved profile states for the knob, in the word the recipe uses (`all`, `auto`, a count). */
function nowOf(key: string, preview: ProfilePreview | null): string | null {
  switch (key) {
    case 'context':
      return valueOf(preview, KNOB.context);
    case 'gpu_layers': {
      const layers = valueOf(preview, X.gpuLayers);
      if (layers !== null) return layers;
      return valueOf(preview, KNOB.placementMode) === 'fit' ? 'auto' : null;
    }
    case 'parallel':
      return valueOf(preview, X.slots);
    case 'kv_cache': {
      const k = valueOf(preview, KNOB.kvK) ?? valueOf(preview, KNOB.kv);
      const v = valueOf(preview, KNOB.kvV) ?? valueOf(preview, KNOB.kv);
      return k !== null && k === v ? k : null;
    }
    case 'reasoning_budget':
      return valueOf(preview, KNOB.reasoningBudget);
    case 'temperature':
      return valueOf(preview, X.temperature);
    case 'top_p':
      return valueOf(preview, X.topP);
    case 'top_k':
      return valueOf(preview, X.topK);
    case 'min_p':
      return valueOf(preview, X.minP);
    default:
      return null;
  }
}

/** Whether every edit states what the saved profile already has. */
function alreadyHas(preview: ProfilePreview | null, edits: readonly KnobEdit[]): boolean {
  return edits.every((edit) => plain(edit.field, valueOf(preview, edit.field)) === plain(edit.field, edit.value));
}

/**
 * The build a cache type needs when the active one lacks it: the name of another build that has the
 * type, `''` when the facts know of none, and `null` when the type is not locked by the build at all.
 */
function buildLock(facts: ProfileFacts | null, key: string, value: string): string | null {
  if (key !== 'kv_cache') return null;
  const lock = facts?.kvTypes.find((type) => type.value === value)?.lock ?? null;
  return lock?.code === 'needs_build' ? (lock.build ?? '') : null;
}

/**
 * What staging one value would do on this page. `gated` is the preview whose gates the controls
 * follow, `baseline` what is saved, `facts` what the engine build can take (or `null` when the
 * daemon cannot say).
 */
export function planOf(
  value: Value,
  preview: { readonly gated: ProfilePreview | null; readonly baseline: ProfilePreview | null },
  facts: ProfileFacts | null,
): Plan {
  const typed = typedOf(value.key, value.value, preview.gated);
  const now = nowOf(value.key, preview.baseline);
  if (typed === null) return { value, status: 'unmapped', edits: [], detail: '', now };
  const build = buildLock(facts, value.key, value.value);
  if (build !== null) return { value, status: build === '' ? 'locked' : 'build', edits: [], detail: build, now };
  const gate = availability(preview.gated, typed.field);
  if (gate.kind === 'absent') return { value, status: 'absent', edits: [], detail: '', now };
  if (gate.kind === 'locked') return { value, status: 'locked', edits: [], detail: gate.reason, now };
  if (alreadyHas(preview.baseline, typed.edits)) return { value, status: 'same', edits: [], detail: '', now };
  if (gate.kind === 'raw') return { value, status: 'raw', edits: typed.edits, detail: gate.arg, now };
  return { value, status: 'change', edits: typed.edits, detail: '', now };
}

/** The plans of every value, in the recipe's order. */
export function plansOf(
  values: readonly Value[],
  preview: { readonly gated: ProfilePreview | null; readonly baseline: ProfilePreview | null },
  facts: ProfileFacts | null,
): readonly Plan[] {
  return values.map((value) => planOf(value, preview, facts));
}

/** Whether staging the plan changes the page: a new value, or one that replaces a raw argument's. */
function changes(plan: Plan): boolean {
  return plan.status === 'change' || plan.status === 'raw';
}

/** The plans that change the page, and the edits they state (the memory is staged through its slider, apart). */
export function stagedBy(plans: readonly Plan[]): { readonly context: number | null; readonly edits: readonly KnobEdit[] } {
  const changing = plans.filter(changes);
  const memory = changing.find((plan) => plan.value.key === 'context' && Number.isFinite(Number(plan.value.value)));
  return {
    context: memory === undefined ? null : Number(memory.value.value),
    edits: changing.filter((plan) => plan !== memory).flatMap((plan) => plan.edits),
  };
}

/** How many settings applying would change. */
export function changeCount(plans: readonly Plan[]): number {
  return plans.filter(changes).length;
}

/**
 * Whether the page already holds everything applying would stage: the memory on the slider and every
 * typed edit as the Expert edits state it. Staged is not saved; the bar's button saves.
 */
export function isStaged(
  plans: readonly Plan[],
  staged: { readonly context: number | null; readonly expert: Readonly<Record<string, string>> },
): boolean {
  const { context, edits } = stagedBy(plans);
  if (context === null && edits.length === 0) return false;
  const memory = context === null || staged.context === context;
  return memory && edits.every((edit) => staged.expert[edit.field] === edit.value);
}
