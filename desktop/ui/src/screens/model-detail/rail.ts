// The estimate rail's numbers, worked out from the preview and nothing else: the window adds no
// arithmetic of its own to the library's estimate. It only places the parts side by side, works out
// what other programs hold on the card (the card's size, less what is free and less what the model
// itself holds, which a restart gives back), and carves the part that does not fit out of the end of
// the drawing. Everything is in MiB; the words put the unit on it.
import type { ProfilePreview } from '../../api/preview';

export type RailPart = 'weights' | 'cache' | 'engine' | 'other' | 'over';

export type VerdictModel =
  /** The launch fits what it will have; `spareMib` is what is left of the card after it and the other programs. */
  | { readonly kind: 'fits'; readonly spareMib: number }
  /** The card would hold it empty, but other programs hold memory now. */
  | { readonly kind: 'tight'; readonly availableMib: number }
  /** More than the whole card. */
  | { readonly kind: 'nofit'; readonly overMib: number }
  /** Not enough is known: no card was read, or the estimate says nothing (weights placed in system memory). */
  | { readonly kind: 'unknown'; readonly why: 'no-card' | 'no-estimate' };

export interface RailModel {
  readonly capacityMib: number | null;
  /** The estimate of the launch alone, or `null` when it says nothing. */
  readonly totalMib: number | null;
  /** What other programs hold on the card. */
  readonly otherMib: number;
  /** What the estimate and the other programs come to, the figure at the head of the rail. */
  readonly usedMib: number;
  readonly parts: Readonly<Record<RailPart, number>>;
  /** The amounts the segments are drawn with: the part past the card is carved out of the end. */
  readonly drawn: Readonly<Record<RailPart, number>>;
  readonly verdict: VerdictModel;
  readonly ram: { readonly totalMib: number | null; readonly otherMib: number };
}

const NONE: Readonly<Record<RailPart, number>> = { weights: 0, cache: 0, engine: 0, other: 0, over: 0 };

/** What other programs hold on the card: the card, less what is free, less what the model holds. */
export function otherOnCard(preview: ProfilePreview): number {
  const { total_mib: total, free_mib: free, held_by_model_mib: held } = preview.gpu;
  if (total === null || free === null) return 0;
  return Math.max(0, total - free - (held ?? 0));
}

function verdictOf(preview: ProfilePreview): VerdictModel {
  const { verdict, estimate, gpu } = preview;
  if (gpu.total_mib === null) return { kind: 'unknown', why: 'no-card' };
  switch (verdict.state) {
    case 'fits':
      return { kind: 'fits', spareMib: Math.max(0, verdict.free_mib - (estimate.total_mib ?? 0)) };
    case 'tight':
      return { kind: 'tight', availableMib: verdict.free_mib };
    case 'nofit':
      return { kind: 'nofit', overMib: verdict.shortfall_mib };
    case 'unknown':
      return { kind: 'unknown', why: 'no-estimate' };
  }
}

/** The parts with `over` taken from the end of the estimate (cache, engine, then weights), never from the other programs. */
function carve(parts: Readonly<Record<RailPart, number>>, over: number): Readonly<Record<RailPart, number>> {
  const drawn = { ...parts, over: 0 };
  let left = Math.max(0, over);
  for (const part of ['cache', 'engine', 'weights'] as const) {
    const take = Math.min(drawn[part], left);
    drawn[part] -= take;
    drawn.over += take;
    left -= take;
  }
  return drawn;
}

export function railOf(preview: ProfilePreview): RailModel {
  const { estimate, gpu, ram } = preview;
  const verdict = verdictOf(preview);
  const otherMib = otherOnCard(preview);
  const parts: Record<RailPart, number> =
    estimate.total_mib === null
      ? { ...NONE, other: otherMib }
      : {
          weights: estimate.weights_mib ?? 0,
          cache: estimate.kv_mib ?? 0,
          engine: estimate.engine_mib,
          other: otherMib,
          over: verdict.kind === 'nofit' ? verdict.overMib : 0,
        };
  const drawn = carve({ ...parts, over: 0 }, parts.over);
  const total = estimate.total_mib;
  return {
    capacityMib: gpu.total_mib,
    totalMib: total,
    otherMib,
    usedMib: (total ?? 0) + otherMib,
    parts,
    drawn,
    verdict,
    ram: {
      totalMib: ram.total_mib,
      otherMib: ram.total_mib !== null && ram.free_mib !== null ? Math.max(0, ram.total_mib - ram.free_mib) : 0,
    },
  };
}
