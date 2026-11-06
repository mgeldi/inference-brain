// The measured situation of a refused start, worked out from the figures of the daemon's reply and
// nothing else: what the card holds for other programs, what the launch needs, and how much of it
// has no room. Pure, so that a test reads the arithmetic apart from the drawing. Every figure is in
// MiB; the words put the unit on it.
import type { PreflightFacts } from '../../api/preflight';

export interface Situation {
  /** The whole card, or `null` when the host did not report it: nothing can be drawn without it. */
  readonly cardMib: number | null;
  /** What programs other than the model hold on the card: the card less what the new model will have. */
  readonly otherMib: number | null;
  /** What the launch needs: its estimate when the reply states one, else its weights. */
  readonly needMib: number | null;
  /** The weights on disk, the part of the need that is the model itself. */
  readonly weightsMib: number | null;
  /** The part of the estimate that is not the weights (the memory and the engine's own); 0 when no estimate is stated. */
  readonly restMib: number;
  /** What the new model will have of the card, after the running one let go. */
  readonly freeMib: number | null;
  /** What has no room: the need less what the card has for it. `null` when either is not known. */
  readonly shortMib: number | null;
  /** The card and the system memory together, the machine the daemon's block is judged against. */
  readonly machineMib: number | null;
  /** The launch needs more than the whole machine holds (a block the daemon decided on its totals). */
  readonly beyondMachine: boolean;
}

function sum(first: number | null, second: number | null): number | null {
  return first === null || second === null ? null : first + second;
}

/** The situation a reply's figures describe. */
export function situationOf(facts: PreflightFacts): Situation {
  const { estimate_mib: estimate, weights_mib: weights, available_mib: free, vram_total_mib: card, ram_total_mib: ram } = facts;
  const need = estimate ?? weights;
  const machine = sum(card, ram);
  const other = card === null || free === null ? null : Math.max(0, card - free);
  const short = need === null || free === null ? null : Math.max(0, need - free);
  const rest = estimate === null || weights === null ? 0 : Math.max(0, estimate - weights);
  return {
    cardMib: card,
    otherMib: other,
    needMib: need,
    weightsMib: weights,
    restMib: rest,
    freeMib: free,
    shortMib: short === 0 ? null : short,
    machineMib: machine,
    beyondMachine: need !== null && machine !== null && need > machine,
  };
}

export type SituationPart = 'other' | 'weights' | 'rest' | 'over';

export interface DrawnPart {
  readonly part: SituationPart;
  /** What it is, for the legend. */
  readonly mib: number;
  /** What the rail draws: the part that has no room is carved out of the end of the launch's own parts. */
  readonly drawnMib: number;
}

/**
 * The parts of the card's rail, in the order they are drawn: other programs, the model's weights,
 * the rest of its estimate, and what has no room. Only a part that has an amount is listed.
 */
export function partsOf(situation: Situation): readonly DrawnPart[] {
  const { otherMib, weightsMib, restMib, shortMib, needMib } = situation;
  // Without a weights figure the whole need is drawn as the model.
  const weights = weightsMib ?? needMib ?? 0;
  const over = shortMib ?? 0;
  const carvedRest = Math.min(restMib, over);
  const carvedWeights = Math.min(weights, over - carvedRest);
  const parts: DrawnPart[] = [
    { part: 'other', mib: otherMib ?? 0, drawnMib: otherMib ?? 0 },
    { part: 'weights', mib: weights, drawnMib: weights - carvedWeights },
    { part: 'rest', mib: restMib, drawnMib: restMib - carvedRest },
    { part: 'over', mib: over, drawnMib: over },
  ];
  return parts.filter((entry) => entry.mib > 0);
}
