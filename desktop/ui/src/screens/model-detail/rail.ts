// The estimate rail's numbers, worked out from the preview and nothing else: the window adds no
// arithmetic of its own to the library's estimate. It only places the parts side by side, works out
// what other programs hold on the card (the card's size, less what is free and less what the model
// itself holds, which a restart gives back), and carves the part that does not fit out of the end of
// the drawing. Everything is in MiB; the words put the unit on it.
import type { ProfilePreview } from '../../api/preview';
import type { ModelRow } from '../../api';
import { partsOf } from '../models/fit';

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

/**
 * What the saved row of a placed launch needs, as the daemon's fit served it for the model list: the
 * card and the memory of the model's card, from the same split. The preview cannot estimate a launch
 * that keeps weights in system memory, and this is the figure the rest of the app says for it.
 */
export interface RailPlan {
  readonly cardMib: number;
  readonly ramMib: number;
  readonly verdict: 'gpu' | 'system';
}

export interface RailModel {
  readonly capacityMib: number | null;
  /** The served need of the saved row, where the preview has no estimate; `null` otherwise. */
  readonly plan: RailPlan | null;
  /**
   * The running model's share of the card, measured or attributed by the daemon, where the preview
   * has no estimate: drawn as the model's part, and the rest of the card's use as other programs.
   * `null` otherwise.
   */
  readonly modelMib: number | null;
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
  /** The host's memory: the running model's share of it (`0` when none runs) and the other programs' part. */
  readonly ram: { readonly totalMib: number | null; readonly modelMib: number; readonly otherMib: number };
}

const NONE: Readonly<Record<RailPart, number>> = { weights: 0, cache: 0, engine: 0, other: 0, over: 0 };

/** What other programs hold on the card: the card, less what is free, less what the model holds. */
export function otherOnCard(preview: ProfilePreview): number {
  const { total_mib: total, free_mib: free, held_by_model_mib: held } = preview.gpu;
  if (total === null || free === null) return 0;
  return Math.max(0, total - free - (held ?? 0));
}

/** The served need of `row`, when the daemon placed it (`gpu` or `system_memory` with a split). */
export function planOf(row: Pick<ModelRow, 'fit'>): RailPlan | null {
  const fit = row.fit;
  if (fit?.split == null) return null;
  if (fit.verdict !== 'gpu' && fit.verdict !== 'system_memory') return null;
  const parts = partsOf(fit.split);
  return { cardMib: parts.onCard, ramMib: parts.inMemory, verdict: fit.verdict === 'gpu' ? 'gpu' : 'system' };
}

/** What the rail is told beside the preview, from the live dashboard: the row's served need and what is in use now. */
export interface RailContext {
  readonly plan: RailPlan | null;
  /**
   * While this model runs, the card's use and the model's share of it, the figures the sidebar meter
   * draws (`gpuMemoryOf`): the daemon's attribution, so the share is a figure under WDDM too. `null`
   * while it does not run.
   */
  readonly card: { readonly usedMib: number; readonly modelMib: number } | null;
  /**
   * The running model's share of system memory (`modelRamMibOf`), whichever model runs; `0` when
   * none does. A switch gives it back, so it is never "other programs"; it is drawn as the model's
   * on this model's own page (`ramOwn`) and left out of the bar on another's.
   */
  readonly ramModelMib: number;
  /** Whether the model that runs is the one of this page. */
  readonly ramOwn?: boolean;
  /**
   * The host's memory on the live dashboard, the figures the sidebar meter says: the rail's system
   * memory reads these when they are there, so one figure has one value. `null` falls back to the preview's.
   */
  readonly host?: { readonly totalMib: number; readonly usedMib: number } | null;
}

const NO_CONTEXT: RailContext = { plan: null, card: null, ramModelMib: 0 };

function ramOf(preview: ProfilePreview, context: RailContext): RailModel['ram'] {
  const { ram } = preview;
  const usedMib =
    context.host != null ? Math.max(0, context.host.usedMib) : ram.total_mib !== null && ram.free_mib !== null ? Math.max(0, ram.total_mib - ram.free_mib) : 0;
  const running = Math.min(usedMib, Math.max(0, context.ramModelMib));
  return { totalMib: context.host?.totalMib ?? ram.total_mib, modelMib: context.ramOwn === true ? running : 0, otherMib: usedMib - running };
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

export function railOf(preview: ProfilePreview, context: RailContext = NO_CONTEXT): RailModel {
  const { estimate, gpu } = preview;
  // Without an estimate the running model is drawn by its share of the card's use, the rest of the
  // use as other programs. Beside an estimate that use holds this model's own part, which the preview
  // already counts as the model's (`held_by_model_mib`, the same share): adding it would count the
  // model twice, so the other programs are what the preview leaves of the card.
  const card = estimate.total_mib === null ? context.card : null;
  const modelMib = card === null ? null : Math.min(card.usedMib, Math.max(0, card.modelMib));
  const verdict = verdictOf(preview);
  const otherMib = card === null || modelMib === null ? otherOnCard(preview) : card.usedMib - modelMib;
  const parts: Record<RailPart, number> =
    estimate.total_mib === null
      ? { ...NONE, weights: modelMib ?? 0, other: otherMib }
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
    plan: total === null ? context.plan : null,
    modelMib,
    totalMib: total,
    otherMib,
    usedMib: (total ?? modelMib ?? 0) + otherMib,
    parts,
    drawn,
    verdict,
    ram: ramOf(preview, context),
  };
}
