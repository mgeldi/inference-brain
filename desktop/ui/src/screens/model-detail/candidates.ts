// The candidate launches the page asks its prices by, built from the options the page draws and
// nothing else: each candidate is what the row would run with **that option** chosen, over the
// edits already staged. The list is the page's — a control it does not draw is not asked for — and
// the shell answers it in one read (`api/costs.ts`).
//
// The knobs of each option come from the same tables the controls stage (`choices.ts` for the
// presets, `expert/profile.ts` for placement, cache and look-ahead), so a price is never quoted for
// an option the page cannot choose, and the price of the chosen option is the figure of the rail.
import { MAX_COST_CANDIDATES, type CostCandidate } from '../../api/costs';
import type { ProfileFacts } from '../../api/expert';
import type { KnobEdit, ProfilePreview } from '../../api/preview';
import { PRESET_IDS, presetOffer } from './choices';
import { COST_ID } from './costs';
import { KNOB } from './knobs';
import {
  COMMON_KV_TYPES,
  PLACEMENTS,
  SPECULATIVE,
  kvEdits,
  layersOf,
  depthOf,
  placementEdits,
  speculativeEdits,
} from './expert/profile';

/** What the page draws, as far as the options of it cost memory. */
export interface CostWanted {
  /** The preview whose gates and values the options are read from (the staged one while editing). */
  readonly preview: ProfilePreview | null;
  /** The edits the page has staged: the base each option is priced over. */
  readonly edits: readonly KnobEdit[];
  readonly mtpHead: boolean | null;
  /** The facts of the file and build: the cache types this engine has, and its layers. */
  readonly facts: ProfileFacts | null;
  /** Whether the row is a llama.cpp row, whose common cache types the page offers without facts. */
  readonly llama: boolean;
}

/** `base` with the fields of `option` in place of its own: the option, chosen. */
function chosen(base: readonly KnobEdit[], option: readonly KnobEdit[]): readonly KnobEdit[] {
  const fields = new Set(option.map((edit) => edit.field));
  return [...base.filter((edit) => !fields.has(edit.field)), ...option];
}

/** The cache types the page lists: the facts of this build, and the common words of the engine. */
export function cacheTypes(facts: ProfileFacts | null, llama: boolean, current: readonly (string | null)[]): readonly string[] {
  const listed = (facts?.kvTypes ?? []).map((type) => type.value);
  const common = llama ? COMMON_KV_TYPES : [];
  const stated = current.filter((type): type is string => type !== null);
  return [...new Set([...listed, ...common, ...stated])];
}

/** The candidates of the presets, the cache types, the placements and the look-ahead. */
export function costCandidates({ preview, edits, mtpHead, facts, llama }: CostWanted): readonly CostCandidate[] {
  const candidates: CostCandidate[] = [];
  // The presets: the bundle the model's file can run, priced as the card that states it.
  for (const id of PRESET_IDS) {
    const offer = presetOffer(preview, id, mtpHead);
    if (!offer.ok) continue;
    candidates.push({ id: COST_ID.preset(id), edits: chosen(edits, offer.edits) });
  }
  // The cache precision: each type the engine has, at the memory of the row as it stands.
  for (const type of cacheTypes(facts, llama, [])) {
    candidates.push({ id: COST_ID.kv(type), edits: chosen(edits, kvEdits(preview, type)) });
  }
  // The placement: each choice of the row, at the layer count the launch states (the stepper's).
  const layers = layersOf(preview) ?? facts?.layers ?? 0;
  for (const choice of PLACEMENTS) {
    candidates.push({ id: COST_ID.placement(choice), edits: chosen(edits, placementEdits(choice, layers)) });
  }
  // The look-ahead: each method, and the memory of the depth the launch drafts at.
  for (const mode of SPECULATIVE) {
    candidates.push({ id: COST_ID.speculative(mode), edits: chosen(edits, speculativeEdits(mode)) });
  }
  const depth = depthOf(preview);
  if (depth !== null) {
    candidates.push({
      id: COST_ID.depth(depth),
      edits: chosen(edits, [
        { field: KNOB.speculativeMode, value: 'mtp' },
        { field: KNOB.speculativeDepth, value: String(depth) },
      ]),
    });
  }
  // The bound is the shell's: the page draws its options in this order, so the last of them is the
  // one that goes unanswered when a page over-asks.
  return candidates.slice(0, MAX_COST_CANDIDATES);
}
