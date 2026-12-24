// The two tiers of the engines (the maintainer's decision for the first release): core engines are
// installed, started and measured with a model by button; preview engines run, are less tested and
// mostly need a model of their own. Nothing is hidden: a preview engine carries one compact tag.

/** The engines of the preview tier, by backend id (the Engines screen's family ids are the same words). */
const PREVIEW: ReadonlySet<string> = new Set(['vllm', 'freetoken', 'polystrata', 'ninfer']);

export type EngineTier = 'core' | 'preview';

/** The tier of an engine by its backend or family id; every engine not named preview is core (llama.cpp, Strata, Basalt, Edge0). */
export function engineTier(id: string): EngineTier {
  return PREVIEW.has(id) ? 'preview' : 'core';
}

/** The place of an engine when nobody chose one: llama.cpp reads the most models, then core, then preview. */
function placeOf(backend: string): number {
  if (backend === 'llama-cpp') return 0;
  return engineTier(backend) === 'core' ? 1 : 2;
}

/**
 * The installed engines in the order a model file nobody chose an engine for tries them. The list of
 * installed engines is alphabetical, which says nothing about them; equal places keep its order.
 */
export function byPreference<T extends { readonly backend: string }>(runtimes: readonly T[]): readonly T[] {
  return [...runtimes].sort((left, right) => placeOf(left.backend) - placeOf(right.backend));
}
