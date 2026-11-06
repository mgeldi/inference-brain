// The recipes of this machine, each with the fit the library worked out for it: what every surface
// that shows a recipe reads (the Models screen, the setup wizard, the model page). The read is
// optional on the API: a daemon that cannot answer it (only the fixture does until the shell has the
// commands) is `unavailable`, and the surface says what it cannot tell instead of staying empty.
import { useEffect, useState } from 'react';

import type { Recipe, RecipeFit } from '../../api/recipes';
import { useApi } from '../../app/AppContext';

export type Suggestions =
  | { readonly state: 'loading' }
  /** The API has no recipes: nothing was looked for. */
  | { readonly state: 'unavailable' }
  | { readonly state: 'failed' }
  | { readonly state: 'ready'; readonly recipes: readonly Recipe[]; readonly fits: Readonly<Record<string, RecipeFit>> };

/** The recipes of this machine, each with the fit the library worked out; a fit that cannot be read is left out. */
export function useRecipes(): Suggestions {
  const slice = useApi().recipes;
  const [suggestions, setSuggestions] = useState<Suggestions>(slice === undefined ? { state: 'unavailable' } : { state: 'loading' });
  useEffect(() => {
    if (slice === undefined) return undefined;
    let current = true;
    const read = async (): Promise<void> => {
      const recipes = await slice.list();
      const fitted = await Promise.all(recipes.map((recipe) => slice.fit(recipe.id).then((fit) => [recipe.id, fit] as const, () => null)));
      const fits = Object.fromEntries(fitted.flatMap((entry) => (entry === null ? [] : [entry])));
      if (current) setSuggestions({ state: 'ready', recipes, fits });
    };
    read().catch(() => {
      if (current) setSuggestions({ state: 'failed' });
    });
    return () => {
      current = false;
    };
  }, [slice]);
  return suggestions;
}
