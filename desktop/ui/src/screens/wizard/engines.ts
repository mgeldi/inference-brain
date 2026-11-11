// Which engines the setup offers and what choosing one does, read from what the product service
// says (`engine_ranking` of the product snapshot, computed in the library from this PC's hardware,
// what each engine declares and the measurements there are). Every engine the product has an
// adapter for is a card, in the library's order; the first engine that can be used is the
// recommendation. Nothing here ranks: it reads the order, the reasons and the route, and decides
// what the primary button of the step does for the card that is chosen. Pure, no words.
import type { EngineRank, ProductSnapshot, Reason, Route, RuntimeRegistration } from '../../api';
import { familyOf, type FamilyId } from '../engines/model';

export const LLAMA = 'llama-cpp';

/** One engine of the step. */
export interface EngineCard {
  readonly backend: string;
  readonly family: FamilyId;
  /** The library's place, from 1. */
  readonly place: number;
  readonly recommended: boolean;
  /** How it gets onto the PC, or why it cannot. */
  readonly route: Route;
  /** What the engine is built for, or was measured at, the strongest first. */
  readonly reasons: readonly Reason[];
  /** What to know before choosing it: caveats, not reasons to choose it. */
  readonly cautions: readonly Reason[];
  /** The registered build, when there is one. */
  readonly installed: RuntimeRegistration | null;
  /** Whether it can be chosen: it can be used here, or it is there already. */
  readonly selectable: boolean;
}

/** What the primary button of the step does for the chosen card. */
export type Action =
  /** The engine is there: go on. */
  | 'continue'
  /** The product installs the tested version. */
  | 'install'
  /** The person has the engine: the adopt dialog opens on it. */
  | 'adopt'
  /** The Engines screen walks through the setup. */
  | 'guided'
  /** Nothing: the engine cannot be used here. */
  | 'blocked';

/** The registered build of `backend`, when there is one. */
export function installedOf(product: ProductSnapshot, backend: string): RuntimeRegistration | null {
  return product.runtimes.find((runtime) => runtime.backend === backend) ?? null;
}

function usable(route: Route): boolean {
  return route.kind === 'automatic' || route.kind === 'adopt' || route.kind === 'guided';
}

function cardOf(product: ProductSnapshot, rank: EngineRank): EngineCard | null {
  const family = familyOf(rank.backend);
  if (family === null) return null;
  const installed = installedOf(product, rank.backend);
  return {
    backend: rank.backend,
    family: family.id,
    place: rank.place,
    recommended: rank.recommended,
    route: rank.route,
    reasons: rank.reasons,
    cautions: rank.cautions,
    installed,
    selectable: installed !== null || usable(rank.route),
  };
}

/** Every engine of the ranking, in the library's order. An engine this build has no name for is left out. */
export function engineCards(product: ProductSnapshot): readonly EngineCard[] {
  return product.engine_ranking.engines
    .map((rank) => cardOf(product, rank))
    .filter((card): card is EngineCard => card !== null)
    .sort((left, right) => left.place - right.place);
}

/**
 * The card the step starts on: an engine that is there already (the step is then done, and the
 * button goes on), else the engine of the pair the person left (`hint`) when it can be chosen, else the
 * recommendation, else the first engine that can be chosen.
 */
export function firstChoice(cards: readonly EngineCard[], hint: string | null = null): string | null {
  const hinted = hint === null ? undefined : cards.find((card) => card.backend === hint && card.selectable);
  const choice = cards.find((card) => card.installed !== null) ?? hinted ?? cards.find((card) => card.recommended) ?? cards.find((card) => card.selectable);
  return choice?.backend ?? null;
}

/** What the primary button does for `card`. */
export function actionOf(card: EngineCard): Action {
  if (card.installed !== null) return 'continue';
  switch (card.route.kind) {
    case 'automatic':
      return 'install';
    case 'adopt':
      return 'adopt';
    case 'guided':
      return 'guided';
    default:
      return 'blocked';
  }
}

/**
 * The engine to offer instead when the chosen one is set up by the person (adopted or guided): the
 * first engine in the library's order that the product installs by itself and that is not there yet.
 */
export function installInstead(cards: readonly EngineCard[], chosen: EngineCard | null): EngineCard | null {
  if (chosen === null) return null;
  const action = actionOf(chosen);
  if (action !== 'adopt' && action !== 'guided') return null;
  return cards.find((card) => card.installed === null && card.route.kind === 'automatic') ?? null;
}

/** The engines that take a tested version from the product: the ones whose plan the step looks up. */
export function installable(cards: readonly EngineCard[]): readonly string[] {
  return cards.filter((card) => card.installed === null && card.route.kind === 'automatic').map((card) => card.backend);
}

/** The backends that can be adopted: every adapter the system has, as the Engines screen offers them. */
export function adoptTargets(product: ProductSnapshot): readonly { readonly backend: string; readonly family: FamilyId }[] {
  return product.support.flatMap((entry) => {
    const family = familyOf(entry.backend);
    return family === null ? [] : [{ backend: entry.backend, family: family.id }];
  });
}
