// The fixture's answer of the per-option prices. FIXTURE-ONLY — nothing here is in the production
// bundle (the dist audit finds no trace of it), and nothing here is the library's arithmetic: the
// truth of a row is the shell's answer, which is `desktop::preview_costs` in the library.
//
// The estimate and the verdict of each candidate come from the fixture's own preview formula
// (`fixturePreview.ts`: the weights on disk, the 2 GiB allowance, 16 KiB of cache per context token
// at f16, scaled by the cache types), asked with that candidate's edits. The **placement split**
// needs the bytes of each layer, and a fixture row has no file to state them, so the split is the
// library's shape over figures this file names: the routed-expert share of a row's file
// (`EXPERT_SHARE`), the file split **evenly over its layers** for a layer count, and one figure per
// drafted token for the look-ahead. An option that moves weights of a row with no experts moves
// none, and a cache the fixture's formula cannot size has no price and names the gap, as the
// library answers.
import type { CostCandidate, CostGap, CostOption, CostPreview } from './costs';
import { ENGINE_ALLOWANCE_MIB, type KnobEdit, type ProfilePreview } from './preview';
import { verdictOf } from './fixturePreview';

/** The routed-expert share of a fixture row's file, by model key: sample data for the split. */
export const EXPERT_SHARE: Readonly<Record<string, number>> = {
  // The design's sample model: 17.8 GB of its 21.4 GB file are routed experts.
  'aster-35b-a3b': 0.83,
};

/** The fixture's layers for a row whose facts state none. */
export const FIXTURE_LAYERS = 48;

/** The memory one drafted token costs of the look-ahead head, in MiB, and the blocks it loads. */
export const MTP_MIB_PER_DRAFT_TOKEN = 205;
export const MTP_DRAFT_BLOCKS = 2;

/** The edits of a candidate as a table of the fields it states. */
function stated(edits: readonly KnobEdit[]): Map<string, string> {
  return new Map(edits.map((edit) => [edit.field, edit.value]));
}

/** A whole number, as the catalog writes one. */
const whole = (value: string | undefined): number | null => (value !== undefined && /^\d+$/.test(value) ? Number(value) : null);

const clamp = (value: number, low: number, high: number): number => Math.min(Math.max(value, low), high);

/** The layers an Auto-Fit launch moves until the card holds it: the smallest count that fits, and
 * every layer when none does. The card is what a restart of the row will have. */
function layersToMove(weights: number, cache: number, allowance: number, target: number, layers: number): number {
  for (let moved = 1; moved <= layers; moved += 1) {
    const kept = (layers - moved) / layers;
    if (weights * kept + cache * kept + allowance <= target) return moved;
  }
  return layers;
}

/** Where the weights of one candidate stand, and the cache that follows them off the card. */
interface Placement {
  readonly weightsRam: number;
  readonly cacheRam: number;
}

function placementOf(stated: ReadonlyMap<string, string>, weights: number, cache: number, experts: number, allowance: number, layers: number, target: number): Placement {
  const mode = stated.get('placement.mode');
  const gpuLayers = stated.get('placement.gpu_layers');
  const inRam = stated.get('placement.moe_experts_in_ram');
  if (inRam !== undefined && inRam !== '' && inRam !== '0') {
    // The routed experts of the first `n` layers, or of every layer, stay in system memory; the
    // cache is the attention's and stands on the card whole.
    const count = whole(inRam);
    const share = inRam === 'all' || inRam === 'on' ? 1 : count === null ? 0 : Math.min(count, layers) / layers;
    return { weightsRam: Math.round(experts * share), cacheRam: 0 };
  }
  // The same readings the Expert row makes of the launch's knobs: the experts first, then a layer
  // count of "all" (every weight on the card), then a number of layers, then the engine's own fit.
  if (gpuLayers === 'all') return { weightsRam: 0, cacheRam: 0 };
  if (mode === 'manual' || (mode === undefined && whole(gpuLayers) !== null)) {
    const kept = whole(gpuLayers) ?? layers;
    const moved = clamp(layers - kept, 0, layers);
    return { weightsRam: Math.round((weights * moved) / layers), cacheRam: Math.round((cache * moved) / layers) };
  }
  const moved = layersToMove(weights, cache, allowance, target, layers);
  return { weightsRam: Math.round((weights * moved) / layers), cacheRam: Math.round((cache * moved) / layers) };
}

/**
 * The fixture's prices of `candidates` for `modelKey`: the estimate, the verdict and the weight
 * split of each candidate launch, in the order it was sent. `read` is the page's **own** preview
 * path — the same answer the rail shows, for the edits of one option — so a price is never a second
 * opinion of the row: the card, the other programs on it, the row's saved knobs and the cache types
 * of the engine all come from it. `layers` is the row's layer count (the facts of its file).
 */
export function fixtureCosts(read: (edits: readonly KnobEdit[]) => ProfilePreview, modelKey: string, candidates: readonly CostCandidate[], layers = FIXTURE_LAYERS): CostPreview {
  const expertsShare = EXPERT_SHARE[modelKey] ?? 0;
  const document = read([]);
  const available = Math.min((document.gpu.free_mib ?? 0) + (document.gpu.held_by_model_mib ?? 0), document.gpu.total_mib ?? Number.MAX_SAFE_INTEGER);
  const options = candidates.map((candidate): CostOption => {
    const preview = read(candidate.edits);
    const { estimate } = preview;
    // The launch this candidate is: the row's own knob values, with the candidate's edits in place
    // of them. A preset states the cache and the look-ahead only, and is priced with the placement
    // the row has, exactly as the library resolves it.
    const statedEdits = new Map([
      ...stated(preview.knobs.flatMap((knob) => (knob.value === null ? [] : [{ field: knob.name, value: knob.value }]))),
      ...stated(candidate.edits),
    ]);
    const depth = whole(statedEdits.get('speculative.depth')) ?? 0;
    const mtp = statedEdits.get('speculative.mode') === 'mtp';
    const draftMib = estimate.weights_mib === null ? null : mtp ? Math.min(depth, MTP_DRAFT_BLOCKS) * MTP_MIB_PER_DRAFT_TOKEN : 0;
    const gap: CostGap | null = estimate.weights_mib === null ? { state: 'weights_unpriced' } : estimate.kv_mib === null ? { state: 'cache_unpriced' } : null;
    if (estimate.weights_mib === null || estimate.kv_mib === null) {
      return {
        id: candidate.id,
        estimate,
        verdict: preview.verdict,
        gpu_mib: null,
        weights_gpu_mib: estimate.weights_mib,
        weights_ram_mib: estimate.weights_mib === null ? null : 0,
        draft_mib: draftMib,
        spills: false,
        gap,
      };
    }
    const allowance = estimate.engine_mib || ENGINE_ALLOWANCE_MIB;
    const where = placementOf(statedEdits, estimate.weights_mib, estimate.kv_mib, Math.round(estimate.weights_mib * expertsShare), allowance, layers, available);
    const weightsGpu = estimate.weights_mib - where.weightsRam;
    const cacheOnCard = estimate.kv_mib - where.cacheRam;
    const spills = where.weightsRam > 0;
    const gpuMib = weightsGpu + cacheOnCard + (estimate.projector_mib ?? 0) + allowance;
    // A launch that leaves weights in system memory has no whole figure to judge, and a launch that
    // leaves the layer count to the engine is `tight` past the card rather than refused: both are
    // the library's rules, and the fixture follows them with the same words.
    const autoFit = statedEdits.get('placement.mode') === 'fit';
    return {
      id: candidate.id,
      estimate,
      verdict: spills ? { state: 'unknown' } : verdictOf(gpuMib, document.gpu, autoFit),
      gpu_mib: gpuMib,
      weights_gpu_mib: weightsGpu,
      weights_ram_mib: where.weightsRam,
      draft_mib: draftMib,
      spills,
      gap: null,
    };
  });
  return {
    model: modelKey,
    engine: document.engine,
    gpu: document.gpu,
    ram: document.ram,
    max_context: document.max_context,
    options,
  };
}
