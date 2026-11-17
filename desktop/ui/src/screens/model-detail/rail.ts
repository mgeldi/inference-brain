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

/** The rail's figures that follow the card and the preview: everything but the host's memory (`RamFigures`), which follows the host's use at every poll. */
export interface CardRail {
  readonly capacityMib: number | null;
  /** The served need of the saved row, where the rail draws no estimate; `null` otherwise. */
  readonly plan: RailPlan | null;
  /**
   * The model's part of the card where the rail draws no estimate, in the model colour: while this
   * model runs, its share as the daemon measured or attributed it (`measured`), the figure Home
   * draws; while it does not and the preview has no estimate, the card part of the
   * row's served need. `null` otherwise.
   */
  readonly modelMib: number | null;
  /** Whether `modelMib` is the running model's share, as against the served need of the row. */
  readonly measured: boolean;
  /** The estimate of the launch alone, or `null` when it says nothing or the share is drawn in its place. */
  readonly totalMib: number | null;
  /** What other programs hold on the card. */
  readonly otherMib: number;
  /** What the estimate and the other programs come to, the figure at the head of the rail. */
  readonly usedMib: number;
  readonly parts: Readonly<Record<RailPart, number>>;
  /** The amounts the segments are drawn with: the part past the card is carved out of the end. */
  readonly drawn: Readonly<Record<RailPart, number>>;
  readonly verdict: VerdictModel;
}

/**
 * The host's memory: the model's part (its share while it runs, else what its served need puts
 * there), the other programs' part, and the head figure, which is the two added up.
 */
export interface RamFigures {
  readonly totalMib: number | null;
  readonly modelMib: number;
  readonly otherMib: number;
  readonly reserveMib: number | null;
}

/** What the rail says: the card's figures and the host's memory. */
export interface RailModel extends CardRail {
  readonly ram: RamFigures;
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

/**
 * The need the rail draws where the estimate says nothing: the saved row's served need, and for a
 * staged edit the fit the preview worked out for that launch (`preview_fit`, the daemon's rule), so
 * every step of the memory slider of a launch with experts in system memory is judged.
 */
export function needOf(staging: boolean, preview: { readonly fit: ModelRow['fit'] } | null, row: Pick<ModelRow, 'fit'>): RailPlan | null {
  if (!staging) return planOf(row);
  const fit = preview?.fit ?? null;
  return fit === null ? null : planOf({ fit });
}

/** What the card's figures are told beside the preview, from the live dashboard: the row's served need and what is in use on the card now. */
export interface CardContext {
  readonly plan: RailPlan | null;
  /**
   * While this model runs, the card's use and the model's share of it, the figures the sidebar meter
   * draws (`gpuMemoryOf`): the daemon's attribution, so the share is a figure under WDDM too. `null`
   * while it does not run.
   */
  readonly card: { readonly usedMib: number; readonly modelMib: number } | null;
  /**
   * Edits are staged: the rail shows a launch that does not run, so an estimate is drawn and not
   * the running model's share.
   */
  readonly staging?: boolean;
  /**
   * What other programs hold on the card as the sidebar meter and Home say it (`gpuMemoryOf`): the
   * card's use less the running model's share. The legend of a served need (`plan`) reads it when
   * it is there, so one figure has one value; `null` falls back to the preview's (`otherOnCard`).
   */
  readonly others?: number | null;
}

/** What the rail is told beside the preview, from the live dashboard: the card's figures and the host's memory. */
export interface RailContext extends CardContext {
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

/**
 * What the host's memory rows are made of besides what the host uses now. The host's use moves at
 * every poll of a live daemon, and the page keeps it out of the rail it hands its sections: the
 * panel that draws it reads it itself (`ramOf`, `EstimateRail`), so a poll draws that panel and not the page.
 */
export interface RamBase {
  /** The preview's reading of the host, the figures the rail falls back to while the dashboard has none. */
  readonly previewTotalMib: number | null;
  readonly previewFreeMib: number | null;
  /** What the host keeps free of any model, the library's one figure. */
  readonly reserveMib: number | null;
  /** What the row's served need puts in system memory; `0` for none. */
  readonly planMib: number;
  /** Whether the model that runs is the one of this page. */
  readonly own: boolean;
  /** The host's memory on the live dashboard; `null` where it has none. */
  readonly hostTotalMib: number | null;
}

/** What follows the host at every poll: the memory in use, and the share of it the running model holds. */
export interface RamNow {
  readonly hostUsedMib: number | null;
  readonly modelMib: number;
}

/** The part of the host's memory that does not move at a poll, from the preview and the page's own state. */
export function ramBaseOf(preview: ProfilePreview, plan: RailPlan | null, own: boolean, hostTotalMib: number | null): RamBase {
  const { ram } = preview;
  return {
    previewTotalMib: ram.total_mib,
    previewFreeMib: ram.free_mib,
    reserveMib: ram.reserve_mib,
    planMib: Math.max(0, plan?.ramMib ?? 0),
    own,
    hostTotalMib,
  };
}

/**
 * The host's memory as the card row draws it: while this model runs, its share and the
 * rest of the use; on another model's page, what the row's served need puts in system memory and
 * the use less the running model's share, which a switch gives back.
 */
export function ramOf(base: RamBase, now: RamNow): RamFigures {
  const host = base.hostTotalMib !== null && now.hostUsedMib !== null;
  const usedMib = host
    ? Math.max(0, now.hostUsedMib)
    : base.previewTotalMib !== null && base.previewFreeMib !== null
      ? Math.max(0, base.previewTotalMib - base.previewFreeMib)
      : 0;
  const running = Math.min(usedMib, Math.max(0, now.modelMib));
  const modelMib = base.own ? running : base.planMib;
  return { totalMib: host ? base.hostTotalMib : base.previewTotalMib, modelMib, otherMib: usedMib - running, reserveMib: base.reserveMib };
}

/** Where a launch the daemon judged to fit leaves the host less system memory than its reserve once the programs running now are counted. */
export interface RamShort {
  /** What the launch holds in system memory. */
  readonly needMib: number;
  /** What the host has for it now: its memory less the other programs' (the running model's own part is given back by a restart). */
  readonly freeMib: number;
  /** What the host keeps free of any model, the library's one figure. */
  readonly reserveMib: number;
}

/**
 * The system memory the launch of `plan` would leave, set against the library's reserve: the
 * figures the RAM bar draws (the host's total and the other programs' part) and the reserve the
 * preview serves, so the page compares and holds no rule. `null` when the launch leaves the reserve
 * or when a figure is not known (an unread host never reads as short).
 */
export function ramShortOf(plan: RailPlan | null, ram: RamFigures): RamShort | null {
  if (plan === null || plan.ramMib <= 0 || ram.totalMib === null || ram.reserveMib === null) return null;
  const freeMib = Math.max(0, ram.totalMib - ram.otherMib);
  return freeMib - plan.ramMib < ram.reserveMib ? { needMib: plan.ramMib, freeMib, reserveMib: ram.reserveMib } : null;
}

/**
 * What the rail draws as the model's part in place of an estimate: the running model's share while
 * this model runs and nothing is staged (also beside an estimate: the share is what the model holds),
 * else the served need of a row the preview cannot estimate. `null` for neither.
 */
function figureOf(preview: ProfilePreview, context: CardContext): { readonly modelMib: number; readonly otherMib: number; readonly measured: boolean } | null {
  const { card } = context;
  if (card !== null && context.staging !== true) {
    const modelMib = Math.min(card.usedMib, Math.max(0, card.modelMib));
    return { modelMib, otherMib: card.usedMib - modelMib, measured: true };
  }
  if (preview.estimate.total_mib !== null || context.plan === null) return null;
  // A plan is a need the daemon judged to fit (`planOf`), and the window never overrides that
  // verdict. The legend says the need as the verdict line does, and the other programs as Home
  // does; only the drawing and the head stay within the card (`railOf`), as the engine places a
  // need on the card less its screen reserve beside other programs that hold more than that now.
  return { modelMib: context.plan.cardMib, otherMib: othersOf(preview, context), measured: false };
}

/** What other programs hold on the card: the sidebar's figure where the rail has it, else the preview's. */
function othersOf(preview: ProfilePreview, context: CardContext): number {
  return context.others ?? otherOnCard(preview);
}

/** The drawing of `parts` within `capacity`: a served need past what the card has left is cut, never the other programs. */
function withinCard(drawn: Readonly<Record<RailPart, number>>, capacity: number | null): Readonly<Record<RailPart, number>> {
  if (capacity === null) return drawn;
  const past = drawn.weights + drawn.cache + drawn.engine + drawn.other - capacity;
  return past > 0 ? { ...drawn, weights: Math.max(0, drawn.weights - past) } : drawn;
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

/** The rail's figures of the card, from the preview and what the card holds now: everything but the host's memory. */
export function cardRailOf(preview: ProfilePreview, context: CardContext = NO_CONTEXT): CardRail {
  const { estimate, gpu } = preview;
  // The model is drawn by one figure where the rail has one (`figureOf`): the rest of the card's
  // use, or what the preview leaves of the card, is the other programs'. The estimate is never drawn
  // beside the running model's share: that use is this model's own part, and adding it would count
  // the model twice.
  const figure = figureOf(preview, context);
  const modelMib = figure?.modelMib ?? null;
  const verdict = verdictOf(preview);
  // Beside an estimate the other programs are the preview's: the estimate and its verdict are one
  // reading of the card, and a figure from another moment would move the head away from it.
  const otherMib = figure === null ? otherOnCard(preview) : figure.otherMib;
  const total = figure === null ? estimate.total_mib : null;
  const parts: Record<RailPart, number> =
    total === null
      ? { ...NONE, weights: modelMib ?? 0, other: otherMib }
      : {
          weights: estimate.weights_mib ?? 0,
          cache: estimate.kv_mib ?? 0,
          engine: estimate.engine_mib,
          other: otherMib,
          over: verdict.kind === 'nofit' ? verdict.overMib : 0,
        };
  const planned = figure !== null && !figure.measured;
  const drawn = planned ? withinCard(parts, gpu.total_mib) : carve({ ...parts, over: 0 }, parts.over);
  const used = (total ?? modelMib ?? 0) + otherMib;
  return {
    capacityMib: gpu.total_mib,
    plan: total === null ? context.plan : null,
    modelMib,
    measured: figure?.measured ?? false,
    totalMib: total,
    otherMib,
    // A planned need the daemon judged to fit is said at the card, not past it.
    usedMib: planned && gpu.total_mib !== null ? Math.min(gpu.total_mib, used) : used,
    parts,
    drawn,
    verdict,
  };
}

/** The whole rail: the card's figures and the host's memory as `context` has it. */
export function railOf(preview: ProfilePreview, context: RailContext = NO_CONTEXT): RailModel {
  const host = context.host ?? null;
  const base = ramBaseOf(preview, context.plan, context.ramOwn === true, host?.totalMib ?? null);
  return { ...cardRailOf(preview, context), ram: ramOf(base, { hostUsedMib: host?.usedMib ?? null, modelMib: context.ramModelMib }) };
}
