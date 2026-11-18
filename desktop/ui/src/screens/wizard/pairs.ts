// What the recommendation step does with the library's lists (`pairs` of the product snapshot): which
// list a purpose shows, which pair is chosen at first, what the button at the foot of the step is,
// and the figures of the bar of a chosen pair. Pure: no React and no words (`pairWords.ts`). The
// window computes no recommendation: the order, the roles and the fit are the library's.
import type { BuildChoice, Pair, PairMachine, PairSetupRequest, PurposeList } from '../../api';
import type { Placement, PurposeId } from '../../api/pairs';

/** Mebibytes in a gigabyte as the window counts memory (1024s, `format.bytes`). */
const MIB_PER_GB = 1024;

/** The purposes of the step, in the order of its switch. */
export const PURPOSE_ORDER: readonly PurposeId[] = ['general', 'coding'];

/** The purpose the recommendation step opens on when nothing names another: the first of its switch. */
export const OPENING_PURPOSE: PurposeId = 'general';

/** A list that says nothing: a producer without a list for the purpose has no candidate for it. */
function emptyList(purpose: PurposeId): PurposeList {
  return {
    purpose,
    top: null,
    alternatives: [],
    manual: [],
    left_out: { too_big: 0, too_slow: 0, disk_short: 0, engine_unavailable: 0 },
    nothing: { because: 'no_candidates' },
  };
}

/**
 * The list of a purpose. A purpose the library has no list for reads as one with no candidates; a
 * list with no top that does not say why reads as "nothing fits" with no cause to word.
 */
export function listOf(product: { readonly pairs: { readonly lists: readonly PurposeList[] } }, purpose: PurposeId): PurposeList {
  const found = product.pairs.lists.find((list) => list.purpose === purpose);
  if (found === undefined) return emptyList(purpose);
  return found.top === null && found.nothing === null ? { ...found, nothing: { because: 'unknown' } } : found;
}

/** Whether the library has a pair to recommend for either purpose: what a resumed setup reads. */
export function hasTopPair(product: { readonly pairs: { readonly lists: readonly PurposeList[] } }): boolean {
  return product.pairs.lists.some((list) => list.top !== null);
}

/** The pairs the radio group offers: the top, then its alternatives in the library's order. */
export function choicesOf(list: PurposeList): readonly Pair[] {
  return list.top === null ? [] : [list.top, ...list.alternatives];
}

/** One engine's pairs of the by-engine section: its top and alternatives, minus the pairs shown above it. */
export interface EngineGroup {
  readonly backend: string;
  readonly pairs: readonly Pair[];
}

/** The by-engine groups, in the library's order; a list without `by_engine` has none, and an engine with nothing new is left out. */
export function engineGroupsOf(list: PurposeList): readonly EngineGroup[] {
  const shown = new Set(choicesOf(list).map((pair) => pair.id));
  return (list.by_engine ?? []).flatMap((entry) => {
    const pairs = [entry.top, ...entry.alternatives].filter((pair) => !shown.has(pair.id));
    return pairs.length === 0 ? [] : [{ backend: entry.backend, pairs }];
  });
}

/**
 * The pairs the library offers for one engine, over both purposes: its group of the list by engine,
 * then the overall choices on that engine, each pair once. What the model step shows first after the
 * person chose that engine; empty when the library has no pair for it on this PC.
 */
export function pairsOfEngine(product: { readonly pairs: { readonly lists: readonly PurposeList[] } }, backend: string): readonly Pair[] {
  const seen = new Set<string>();
  return product.pairs.lists
    .flatMap((list) => [
      ...(list.by_engine ?? []).filter((entry) => entry.backend === backend).flatMap((entry) => [entry.top, ...entry.alternatives]),
      ...choicesOf(list).filter((pair) => pair.backend === backend),
    ])
    .filter((pair) => {
      if (seen.has(pair.id)) return false;
      seen.add(pair.id);
      return true;
    });
}

/**
 * The pairs of `backend` that fit nowhere on this PC (`too_big` of the lists), each once and none that
 * fits: the way an engine is chosen by hand lists them after the ones that fit, with what they need.
 */
export function tooBigOfEngine(product: { readonly pairs: { readonly lists: readonly PurposeList[] } }, backend: string): readonly Pair[] {
  const fitting = new Set(pairsOfEngine(product, backend).map((pair) => pair.id));
  const seen = new Set<string>();
  return product.pairs.lists
    .flatMap((list) => list.too_big ?? [])
    .filter((pair) => {
      if (pair.backend !== backend || fitting.has(pair.id) || seen.has(pair.id)) return false;
      seen.add(pair.id);
      return true;
    });
}

/**
 * Whether the model step lists pairs of `backend` (those that fit, or those that fit nowhere with a
 * warning): the step's "no tested models are listed for this engine" is not said beside them.
 */
export function engineOffers(product: { readonly pairs: { readonly lists: readonly PurposeList[] } }, backend: string | null): boolean {
  return backend !== null && (pairsOfEngine(product, backend).length > 0 || tooBigOfEngine(product, backend).length > 0);
}

/** The value of the last choice of the list, "None of these – I'll set it up myself": no pair, the manual way. */
export const OWN_CHOICE = '__own__';

/** The pair that is chosen before the person chooses: the top of the list. */
export function initialChoice(list: PurposeList): string | null {
  return list.top?.id ?? null;
}

/** The chosen pair among the choices and the engine groups; the top when the id is not (or no longer) one of them. */
/** The purpose whose list offers the pair `id`, among its choices or its engines' groups; `null` when none does. */
export function purposeOfPair(product: { readonly pairs: { readonly lists: readonly PurposeList[] } }, id: string | null): PurposeId | null {
  if (id === null) return null;
  const offers = (list: PurposeList): boolean => [...choicesOf(list), ...engineGroupsOf(list).flatMap((group) => group.pairs)].some((pair) => pair.id === id);
  const purpose = product.pairs.lists.find(offers)?.purpose ?? null;
  return purpose === 'general' || purpose === 'coding' ? purpose : null;
}

export function chosenPair(list: PurposeList, id: string | null): Pair | null {
  const choices = choicesOf(list);
  const grouped = engineGroupsOf(list).flatMap((group) => group.pairs);
  return [...choices, ...grouped].find((pair) => pair.id === id) ?? choices[0] ?? null;
}

// --- the foot of the step ---------------------------------------------------------------------------

/**
 * Why the primary button of a list that has a pair is off: the build cannot set a pair up by itself
 * (`unavailable`), the pair is one the one button cannot set up (`by_hand`), or the library did not say
 * where it runs (`place_unknown`), which the shell needs to know.
 */
export type PrimaryReason = 'unavailable' | 'by_hand' | 'place_unknown';

/**
 * What the primary button of the step is. With a pair to set up it is "Set up and start" beside
 * "Choose manually"; it is off, with its reason, while the build cannot set a pair up by itself, for a pair
 * the one button cannot set up, and for a pair whose place this build does not know. Without a pair the
 * step has one way on: "Choose manually".
 */
export interface PairPrimary {
  readonly action: 'set_up' | 'choose_manually';
  readonly disabled: boolean;
  readonly reason: PrimaryReason | null;
  /** "Choose manually" beside the primary button. */
  readonly alternative: boolean;
}

export function primaryOf(args: {
  readonly chosen: Pair | null;
  /** The shell can set a pair up (`api.pairs` is there). */
  readonly canSetUp: boolean;
}): PairPrimary {
  const { chosen, canSetUp } = args;
  if (chosen === null) return { action: 'choose_manually', disabled: false, reason: null, alternative: false };
  if (!canSetUp) return { action: 'set_up', disabled: true, reason: 'unavailable', alternative: true };
  if (chosen.setup.kind !== 'one_button') return { action: 'set_up', disabled: true, reason: 'by_hand', alternative: true };
  if (requestOf(chosen) === null) return { action: 'set_up', disabled: true, reason: 'place_unknown', alternative: true };
  return { action: 'set_up', disabled: false, reason: null, alternative: true };
}

// --- the bar of a chosen pair --------------------------------------------------------------------------

/** The figures of a fit bar, in GB: what stands on the card, what stands in system memory, and the scale. */
export interface BarShape {
  readonly gpuGb: number;
  readonly ramGb: number;
  /** The whole track: the card, the system memory, or both. */
  readonly scaleGb: number;
  /** The capacity mark: the end of the card, or of the track. */
  readonly markGb: number;
}

const gb = (mib: number): number => mib / MIB_PER_GB;

/**
 * From this much system memory beside the card, a pair placed on the card by its floor is also in
 * system memory for the person who reads it. A pack of an engine's own format is placed by the
 * floor it states (the library calls it `card`, because the engine places it itself and its row
 * carries no placement field), and the figure beside the card is what it pins in system memory:
 * 2.4 GiB of token embedding for one pack, 40.3 GiB for another. The first is the engine's own
 * overhead, which the product's reserve of system memory (4 GiB at the least) already covers, and
 * the second is half of the pack.
 */
const MEMORY_BESIDE_THE_CARD_MIB = 4096;

/**
 * Where a placement is to be told: `card` for a model that stands on the card, `processor`, and
 * `experts_in_memory` for the card and the system memory together, which is also what a pack on the
 * card with a large pinned share in system memory reads as. The kind the library sent stays what the
 * one button asks for (`requestOf`); this is only how the placement is worded and drawn.
 */
export function shownKind(placement: Placement): Placement['kind'] {
  if (placement.kind === 'card' && (placement.ram_mib ?? 0) >= MEMORY_BESIDE_THE_CARD_MIB) return 'experts_in_memory';
  return placement.kind;
}

/**
 * Where a pair stands against the memory it runs in, at the scale of that memory so that the pairs
 * of one list compare: the card (a model on the card), the system memory (on the processor), or the
 * card and the system memory together with the mark at the end of the card (the experts of a large
 * model in system memory). `null` for a pair that is not judged.
 */
export function barOf(placement: Placement | null, machine: PairMachine | null): BarShape | null {
  if (placement === null) return null;
  const card = placement.card_mib;
  const ram = placement.ram_mib;
  const cardTotal = machine?.card_mib ?? null;
  const ramTotal = machine?.ram_mib ?? null;
  switch (shownKind(placement)) {
    case 'card': {
      if (card === null) return null;
      const scale = gb(Math.max(cardTotal ?? 0, card));
      return { gpuGb: gb(card), ramGb: 0, scaleGb: scale, markGb: gb(cardTotal ?? card) };
    }
    case 'processor': {
      if (ram === null) return null;
      const scale = gb(Math.max(ramTotal ?? 0, ram));
      return { gpuGb: 0, ramGb: gb(ram), scaleGb: scale, markGb: scale };
    }
    case 'experts_in_memory': {
      if (card === null || ram === null) return null;
      const cardSize = Math.max(cardTotal ?? 0, card);
      const scale = gb(cardSize + Math.max(ramTotal ?? 0, ram));
      return { gpuGb: gb(card), ramGb: gb(ram), scaleGb: scale, markGb: gb(cardSize) };
    }
    default:
      return null;
  }
}

// --- the request of the one button and the engine build ---------------------------------------------------

/**
 * What the one button asks of the shell for a pair: the candidate, the memory and the place, exactly as
 * the card shows them. `null` for a pair that is not judged or whose place this build does not know.
 */
export function requestOf(pair: Pair): PairSetupRequest | null {
  const { placement } = pair;
  if (placement === null || placement.kind === 'unknown') return null;
  return { id: pair.id, context: placement.context, placement: placement.kind };
}

/**
 * Whether the plan of the pair's engine is worth looking up: the engine is not installed, the product
 * installs it by itself, and a card was read (so a plan for the processor would be a surprise).
 */
export function wantsPlan(pair: Pair | null, machine: PairMachine | null): pair is Pair {
  return pair !== null && pair.engine_installed === null && pair.engine_route.kind === 'automatic' && machine?.judged_on.kind === 'card';
}

/** Whether a plan installs a build that runs on the processor although a card was read. */
export function usesProcessor(build: BuildChoice | null): build is BuildChoice {
  return build?.kind === 'cpu';
}
