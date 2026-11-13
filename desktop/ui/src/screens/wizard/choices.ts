// The cards of the model step: the curated suggestions (recipes, each with the fit the library
// worked out for this machine) and the models that are already on this PC, at most six in all. A
// suggestion can only be taken when its file is here: the download comes with the Hugging Face
// search, so a suggestion whose file is not on this PC says so and says how to use it today (choose
// the file). A model that is here is judged like any row of the Models screen, by the figures the
// daemon serves. Pure, no words.
import type { ModelRow } from '../../api';
import type { Recipe, RecipeFit } from '../../api/recipes';
import type { FitTone } from '../../components/state/FitLabel';
import { rowOfRecipe } from '../recipes/match';

/** The most cards the step draws: a curated set, never a catalog. */
export const MAX_CARDS = 6;

export interface Entry {
  /** The recipe's id, or the catalog key for a model with no recipe. */
  readonly id: string;
  /** The suggestion, when there is one. */
  readonly recipe: Recipe | null;
  readonly fit: RecipeFit | null;
  /** The catalog row that holds this model on this PC, when it is here. */
  readonly row: ModelRow | null;
  /** The one suggestion that is measured, fits as written and is here or can be taken. */
  readonly recommended: boolean;
}

export { rowOfRecipe };

export type RecipeVerdictKind =
  /** Fits the card the way the recipe was measured. */
  | 'fits'
  /** Fits once the memory is lowered to `context`. */
  | 'lowered'
  /** Part of the weights stay in system memory: slower. */
  | 'system'
  /** The recipe needs a build this machine may not have. */
  | 'needs-build'
  /** The library did not work a fit out. */
  | 'unknown';

export interface RecipeVerdict {
  readonly kind: RecipeVerdictKind;
  readonly tone: FitTone;
  /** The memory the fit lands on, in tokens, when it has one. */
  readonly context: number | null;
}

/** What the fit of a suggestion says for this machine, in a word the card draws. */
export function recipeVerdict(recipe: Recipe, fit: RecipeFit | null): RecipeVerdict {
  const context = fit?.context ?? null;
  if (fit?.fitted !== true) return { kind: 'unknown', tone: 'idle', context };
  if (recipe.requires.length > 0) return { kind: 'needs-build', tone: 'missing', context };
  if (fit.lowered.some((lowering) => lowering.key === 'gpu_layers')) return { kind: 'system', tone: 'half', context };
  if (fit.lowered.some((lowering) => lowering.key === 'context')) return { kind: 'lowered', tone: 'good', context };
  return { kind: 'fits', tone: 'good', context };
}

/** Whether a suggestion is the kind to recommend: measured (not an example) and fits as measured. */
function recommendable(recipe: Recipe, fit: RecipeFit | null): boolean {
  return recipe.status === 'measured' && recipeVerdict(recipe, fit).kind === 'fits';
}

/**
 * The cards: the models that are on this PC first (a suggestion whose file is here, then the ones no
 * suggestion names), then the suggestions in the order they were curated, six in all. The first measured suggestion that fits as written is the
 * recommended one; none is recommended when none is.
 */
export function entriesOf(recipes: readonly Recipe[], fits: Readonly<Record<string, RecipeFit>>, rows: readonly ModelRow[]): readonly Entry[] {
  const used = new Set<string>();
  const suggested = recipes.map((recipe): Entry => {
    const row = rowOfRecipe(recipe, rows);
    if (row !== null) used.add(row.key);
    return { id: recipe.id, recipe, fit: fits[recipe.id] ?? null, row, recommended: false };
  });
  const recommendedId = suggested.find((entry) => entry.recipe !== null && recommendable(entry.recipe, entry.fit))?.id ?? null;
  const own = rows
    .filter((row) => row.available && !used.has(row.key))
    .map((row): Entry => ({ id: row.key, recipe: null, fit: null, row, recommended: false }));
  // What is on this PC comes first: it is the part that can be taken, and it must not be crowded out.
  const ordered = [...suggested, ...own].sort((a, b) => Number(b.row !== null) - Number(a.row !== null));
  return ordered.slice(0, MAX_CARDS).map((entry) => ({ ...entry, recommended: entry.id === recommendedId }));
}

/**
 * The cards of the step after the person chose `engine` on the engine step: only what that engine
 * runs, its models on this PC and its suggestions (WIN-254). Every card when no engine was chosen.
 */
export function entriesFor(recipes: readonly Recipe[], fits: Readonly<Record<string, RecipeFit>>, rows: readonly ModelRow[], engine: string | null): readonly Entry[] {
  if (engine === null) return entriesOf(recipes, fits, rows);
  return entriesOf(
    recipes.filter((recipe) => recipe.backend === engine),
    fits,
    rows.filter((row) => row.backend_kind === engine),
  );
}

/** How many models are on this PC that the cards leave out. */
export function leftOut(entries: readonly Entry[], rows: readonly ModelRow[]): number {
  const shown = new Set(entries.flatMap((entry) => (entry.row === null ? [] : [entry.row.key])));
  return rows.filter((row) => row.available && !shown.has(row.key)).length;
}

/** The entry to start on: the recommended one when it can be taken, else the first that can. */
export function firstChoice(entries: readonly Entry[]): string | null {
  const here = entries.filter((entry) => entry.row !== null);
  const pick = here.find((entry) => entry.recommended) ?? here[0];
  return pick?.row?.key ?? null;
}
