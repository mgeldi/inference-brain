// What the Versions card says of its switch, worked out from the facts the window read:
// whether the person turned the offers on, whether the window is still reading, which engines the
// switch applies to at all (only the ones Inference Brain installed: the product lists an offer for a
// build of its own), and what the release feed found. Pure: the words and the drawing live in the card.
import type { FamilyId, Overview, System } from './model';

/** One offer the feed found: the engine it belongs to and the version it names. */
export interface OfferFound {
  readonly family: FamilyId;
  readonly version: string;
}

/** What the window knows at the moment the card draws. */
export interface OffersAsking {
  /** The switch as the product state has it. */
  readonly enabled: boolean;
  /** A read of the facts is open: the card says it is looking. */
  readonly checking: boolean;
  /** How many engines the switch applies to: the builds Inference Brain installed. */
  readonly applies: number;
  /** The offers of the read. */
  readonly offers: readonly OfferFound[];
  /** When the window read the facts, or `null` before the first read. */
  readonly checkedAtMs: number | null;
  /** Whether the engine of the panel has a source of newer versions at all. */
  readonly source: boolean;
}

export type OffersState =
  /** Off: the tested versions are all there is, and the card asks for nothing. */
  | { readonly state: 'off' }
  /** The window is reading what the feed found. */
  | { readonly state: 'checking' }
  /** On, and no engine here is one the app installed: the switch has nothing to offer for. */
  | { readonly state: 'noEngines' }
  /** On, and the feed named something newer. */
  | { readonly state: 'found'; readonly offers: readonly OfferFound[] }
  /** On, and the feed found nothing newer; `checkedAtMs` is when it looked. */
  | { readonly state: 'none'; readonly checkedAtMs: number | null }
  /**
   * On, and the engine of the panel has no source of newer versions: nothing was looked up for it,
   * so the card must not claim that a check found nothing newer.
   */
  | { readonly state: 'noSource' };

/** The engines the switch applies to, and the offers the read named, from the rows of the screen. */
export function offersOf(overview: Overview): { readonly applies: number; readonly found: readonly OfferFound[] } {
  const builds = overview.families.flatMap((family) => family.rows).flatMap((row) => (row.kind === 'build' ? [row] : []));
  // A build of the product's own, on a line this release has a recipe for: what an offer can name.
  const applies = builds.filter((build) => build.runtime.ownership === 'managed' && build.pinned !== null).length;
  const found = builds.flatMap((build) => (build.update?.kind === 'offer' ? [{ family: build.family, version: build.update.version }] : []));
  return { applies, found };
}

/** The state the card draws. */
export function offersState(asking: OffersAsking): OffersState {
  // The reading belongs to the person's action: while it is open the card says it is looking, whatever
  // the setting the last read left behind (the switch they just moved is not in the facts yet).
  if (asking.checking) return { state: 'checking' };
  if (!asking.enabled) return { state: 'off' };
  if (asking.applies === 0) return { state: 'noEngines' };
  if (asking.offers.length > 0) return { state: 'found', offers: asking.offers };
  // Nothing was found, and only an engine the feed covers can have been looked up for: for every
  // other engine the card says that nothing is looked up, not that nothing newer was found.
  if (!asking.source) return { state: 'noSource' };
  return { state: 'none', checkedAtMs: asking.checkedAtMs };
}

/**
 * Which system the card informs about: the Windows sentence stands on Windows, the Linux one on Linux.
 * Both sentences are about vLLM's two routes (natively on Windows, the upstream Linux build in
 * WSL2), so they are told in vLLM's own panel only: in the panel of another engine they would be
 * words about an engine that is not there.
 */
export function versionsNote(system: System, family: FamilyId | null): 'windows' | 'linux' | null {
  if (family !== 'vllm') return null;
  return system === 'windows' ? 'windows' : system === 'linux' ? 'linux' : null;
}
