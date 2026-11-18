// The two tiers of the engines (the maintainer's decision for the first release): core engines are
// installed, started and measured with a model by button; preview engines run, are less tested and
// mostly need a model of their own. Nothing is hidden: a preview engine carries one compact tag.

/** The engines of the preview tier, by backend id (the Engines screen's family ids are the same words). */
const PREVIEW: ReadonlySet<string> = new Set(['vllm', 'freetoken', 'polystrata', 'ninfer', 'basalt']);

export type EngineTier = 'core' | 'preview';

/** The tier of an engine by its backend or family id; every engine not named preview is core (llama.cpp, Strata, Edge0). */
export function engineTier(id: string): EngineTier {
  return PREVIEW.has(id) ? 'preview' : 'core';
}
