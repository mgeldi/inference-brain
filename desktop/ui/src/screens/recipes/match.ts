// Which catalog row a recipe is about: the same repository, or the same file name. The setup wizard
// pairs its suggestions with the models on this PC by it, the Models screen marks the suggestions
// that are already here, and the model page finds the recipes of its model.
import type { ModelRow } from '../../api';
import type { Recipe } from '../../api/recipes';

/** The last part of a path or a file name, lower case: what a recipe's `file` is compared with. */
function leaf(path: string): string {
  return (path.split(/[\\/]/).pop() ?? '').toLowerCase();
}

/** Whether `row` is `recipe`'s model: the same repository, or the same file name. */
export function isRecipeOf(recipe: Recipe, row: ModelRow): boolean {
  const file = recipe.file.toLowerCase();
  return row.model_ref === recipe.model || leaf(row.local_path ?? row.file) === file || leaf(row.file) === file;
}

/** The row of the catalog that holds `recipe`'s model on this PC: one whose weights are here. */
export function rowOfRecipe(recipe: Recipe, rows: readonly ModelRow[]): ModelRow | null {
  return rows.find((row) => row.available && isRecipeOf(recipe, row)) ?? null;
}

/** The recipes whose model is `row`, whether or not its weights are here yet (the page can stage settings for a download in progress). */
export function recipesOfRow(row: ModelRow, recipes: readonly Recipe[]): readonly Recipe[] {
  return recipes.filter((recipe) => isRecipeOf(recipe, row));
}

/** What is not on this PC first (the part a person comes for), each group in the order the library curated. */
export function orderedRecipes(recipes: readonly Recipe[], rows: readonly ModelRow[]): readonly Recipe[] {
  const here = (recipe: Recipe): boolean => rowOfRecipe(recipe, rows) !== null;
  return [...recipes.filter((recipe) => !here(recipe)), ...recipes.filter(here)];
}
