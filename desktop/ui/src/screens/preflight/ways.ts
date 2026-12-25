// The ways out of a refused start, each one checked before it is offered. Nothing here is promised
// from the figures of the refusal alone: "less memory" is the largest memory the profile preview
// says fits now, "part in system memory" is the engine's own placement as the preview
// reads it, and "ask the holding app" exists only when a hook is set up that applies to the model.
// A way that cannot be taken stays in its place and says why (a `locked` way), in words the screen
// writes from these reasons: the refusal's code is worded by the window, and a code it has no words
// for keeps the library's own sentence, marked as its words.
import type { IbApi } from '../../api';
import type { JsonValue, ModelRow, ProductSnapshot } from '../../api';
import type { KnobEdit, ProfilePreview } from '../../api/preview';
import type { PreflightFacts } from '../../api/preflight';
import { catalogRowOf, fieldsFor } from '../model-detail/apply';
import { stopsFor, tokensOf } from '../model-detail/context';
import { ceilingWith, contextChange, extensionOf } from '../model-detail/reach';
import { availability, KNOB, valueOf, type Availability } from '../model-detail/knobs';
import { PLACEMENT_FIT } from '../model-detail/staging';
import { hooksOf, type HookEntry } from '../settings/model';
import { situationOf } from './situation';

/** Why a way is not offered. */
export type WhyNot =
  /** The library refuses a setting it cannot write: `reason` is its sentence, and when the refusal is
   * a kind the window words, `code` is that stable word with `field` and `option`, the names its
   * words fill. */
  | { readonly kind: 'library'; readonly reason: string; readonly code?: string; readonly field?: string | null; readonly option?: string | null }
  /** A raw argument of the row states the setting: a typed edit would be ignored. */
  | { readonly kind: 'raw'; readonly arg: string }
  /** The engine declares no such setting. */
  | { readonly kind: 'absent' }
  /** No smaller memory fits what is free now. */
  | { readonly kind: 'none-fits' }
  /** The edit would rewrite the row's raw arguments: that is shown on the model's page, not decided here. */
  | { readonly kind: 'lift' }
  /** The model's present memory is not known. */
  | { readonly kind: 'no-context' }
  /** The weights alone are more than the card and the system memory hold together. */
  | { readonly kind: 'too-big'; readonly machineMib: number }
  /** The model already lets the engine place the rest in system memory. */
  | { readonly kind: 'already' }
  /** The row is not in the catalog the window can write. */
  | { readonly kind: 'not-in-catalog' }
  /** The preview could not be asked for. */
  | { readonly kind: 'preview'; readonly words: string }
  | { readonly kind: 'no-hook' }
  | { readonly kind: 'hooks-skip' };

/** The edit a way makes before it starts again. */
export interface Edit {
  /** The `fields` of the `edit_model` action. */
  readonly fields: JsonValue;
}

export type LessWay =
  | {
      readonly state: 'open';
      /** The memory to start with, in tokens per slot. */
      readonly tokens: number;
      /** The memory it replaces. */
      readonly current: number;
      /** What is left of the card with it, in MiB; `null` when the preview states none. */
      readonly spareMib: number | null;
      readonly edit: Edit;
    }
  | { readonly state: 'locked'; readonly why: WhyNot };

export type SystemWay =
  | { readonly state: 'open'; readonly edit: Edit }
  | { readonly state: 'locked'; readonly why: WhyNot };

export type HookWay =
  | {
      readonly state: 'open';
      /** The names of the hooks that will be sent, in catalog order. */
      readonly names: readonly string[];
      /** The longest the daemon waits for all of them, in milliseconds. */
      readonly waitMs: number;
    }
  | { readonly state: 'locked'; readonly why: WhyNot };

export interface Ways {
  readonly less: LessWay;
  readonly system: SystemWay;
  readonly hook: HookWay;
}

export type WayName = keyof Ways;

/** The order the ways are offered in, and the first of them that is open is the one chosen. */
export const WAY_ORDER: readonly WayName[] = ['less', 'system', 'hook'];

/** The first way that can be taken, or `null` when none can. */
export function firstOpen(ways: Ways): WayName | null {
  return WAY_ORDER.find((name) => ways[name].state === 'open') ?? null;
}

export interface WaysInput {
  readonly modelKey: string;
  readonly facts: PreflightFacts;
  readonly product: ProductSnapshot | null;
  readonly row: Pick<ModelRow, 'slot_policy' | 'effective_slots'> | null;
}

type Previewer = Pick<IbApi, 'preview'>;

function whyOf(gate: Availability): WhyNot | null {
  switch (gate.kind) {
    case 'editable':
      return null;
    case 'locked':
      // The code rides along only where the window words it; a gate that carries none stays the
      // library's plain sentence, which the screen marks with its lead.
      return gate.code === undefined
        ? { kind: 'library', reason: gate.reason }
        : { kind: 'library', reason: gate.reason, code: gate.code, field: gate.field, option: gate.option };
    case 'raw':
      return { kind: 'raw', arg: gate.arg };
    case 'absent':
      return { kind: 'absent' };
  }
}

function wordsOf(failure: unknown): string {
  return failure instanceof Error ? failure.message.trim() : '';
}

/** The fields an edit writes to the catalog row of the model, or why they cannot be written. `unset` are the fields that leave the row (the rope fields of an extension taken back). */
function editOf(input: Omit<WaysInput, 'facts'>, edits: readonly KnobEdit[], preview: ProfilePreview, unset: readonly string[] = []): Edit | WhyNot {
  const catalog = catalogRowOf(input.product, input.modelKey);
  if (catalog === null || input.row === null) return { kind: 'not-in-catalog' };
  // An edit that moves raw arguments into the profile is the model page's decision, with the change to the command shown.
  if (preview.lift_required !== null) return { kind: 'lift' };
  return { fields: fieldsFor({ row: input.row, catalog, edits, lift: null, unset }) };
}

function isEdit(value: Edit | WhyNot): value is Edit {
  return 'fields' in value;
}

/** The edit that puts the memory of the model at `tokens`, or `null` where its page has to decide it. */
export async function contextEdit(api: Previewer, input: Omit<WaysInput, 'facts'>, tokens: number): Promise<Edit | null> {
  const baseline = await api.preview(input.modelKey, []);
  if (whyOf(availability(baseline, KNOB.context)) !== null) return null;
  const change = contextChange(baseline, tokens);
  const edit = editOf(input, change.edits, await api.preview(input.modelKey, change.edits, undefined, change.unset), change.unset);
  return isEdit(edit) ? edit : null;
}

/** The largest memory below the present one that the preview says fits now. */
async function lessWay(api: Previewer, input: WaysInput, baseline: ProfilePreview, stale: () => boolean): Promise<LessWay> {
  const gate = whyOf(availability(baseline, KNOB.context));
  if (gate !== null) return { state: 'locked', why: gate };
  const current = tokensOf(valueOf(baseline, KNOB.context));
  if (current === null) return { state: 'locked', why: { kind: 'no-context' } };
  // The stops the model page offers for this row, long ones and the extension's included; a lower
  // memory of a stretched row is asked for with the extension it needs, or without the one it no longer does.
  const extension = extensionOf(baseline);
  const offered = extension?.stops.map((stop) => stop.tokens) ?? [];
  const lower = stopsFor([current], ceilingWith(baseline, extension), offered).filter((stop) => stop < current).reverse();
  for (const tokens of lower) {
    if (stale()) break;
    const change = contextChange(baseline, tokens);
    const preview = await api.preview(input.modelKey, change.edits, undefined, change.unset);
    if (preview.verdict.state !== 'fits') continue;
    const edit = editOf(input, change.edits, preview, change.unset);
    if (!isEdit(edit)) return { state: 'locked', why: edit };
    return { state: 'open', tokens, current, spareMib: Math.max(0, preview.verdict.free_mib - (preview.estimate.total_mib ?? 0)), edit };
  }
  return { state: 'locked', why: { kind: 'none-fits' } };
}

/** The engine's own placement: what does not fit on the card goes to system memory. */
async function systemWay(api: Previewer, input: WaysInput, baseline: ProfilePreview): Promise<SystemWay> {
  const gate = whyOf(availability(baseline, KNOB.placementMode));
  if (gate !== null) return { state: 'locked', why: gate };
  if (valueOf(baseline, KNOB.placementMode) === PLACEMENT_FIT) return { state: 'locked', why: { kind: 'already' } };
  const { machineMib, weightsMib } = situationOf(input.facts);
  if (machineMib !== null && weightsMib !== null && weightsMib > machineMib) {
    return { state: 'locked', why: { kind: 'too-big', machineMib } };
  }
  const edits: KnobEdit[] = [{ field: KNOB.placementMode, value: PLACEMENT_FIT }];
  const preview = await api.preview(input.modelKey, edits);
  // With the weights placed by the engine the estimate may say nothing; only a "does not fit" is an answer.
  if (preview.verdict.state === 'nofit') return { state: 'locked', why: { kind: 'none-fits' } };
  const edit = editOf(input, edits, preview);
  return isEdit(edit) ? { state: 'open', edit } : { state: 'locked', why: edit };
}

/** The hooks that apply to `modelKey`: the daemon sends each one unless the model is on its skip list. */
export function hooksFor(hooks: readonly HookEntry[], modelKey: string): readonly HookEntry[] {
  return hooks.filter((hook) => !hook.skipModels.includes(modelKey));
}

/** "Ask the holding app" is the hook the daemon already sends before a start, sent again. */
export function hookWay(product: ProductSnapshot | null, modelKey: string): HookWay {
  const all = product === null ? [] : hooksOf(product.catalog.settings);
  if (all.length === 0) return { state: 'locked', why: { kind: 'no-hook' } };
  const applying = hooksFor(all, modelKey);
  if (applying.length === 0) return { state: 'locked', why: { kind: 'hooks-skip' } };
  return { state: 'open', names: applying.map((hook) => hook.name), waitMs: applying.reduce((sum, hook) => sum + hook.timeoutMs, 0) };
}

/** `work`'s answer, or the locked way a preview that cannot be had makes of it. */
async function guarded<T extends { readonly state: string }>(work: () => Promise<T>): Promise<T | { readonly state: 'locked'; readonly why: WhyNot }> {
  try {
    return await work();
  } catch (failure) {
    return { state: 'locked', why: { kind: 'preview', words: wordsOf(failure) } };
  }
}

/**
 * The three ways out for a refused start of `input.modelKey`. A preview that cannot be had locks the
 * way that needs it, with the shell's words, and leaves the others alone. `stale` is asked between
 * previews, so that a modal that has moved on stops asking.
 */
export async function computeWays(api: Previewer, input: WaysInput, stale: () => boolean = () => false): Promise<Ways> {
  const hook = hookWay(input.product, input.modelKey);
  let baseline: ProfilePreview;
  try {
    baseline = await api.preview(input.modelKey, []);
  } catch (failure) {
    const why: WhyNot = { kind: 'preview', words: wordsOf(failure) };
    return { less: { state: 'locked', why }, system: { state: 'locked', why }, hook };
  }
  const less = await guarded(() => lessWay(api, input, baseline, stale));
  const system = await guarded(() => systemWay(api, input, baseline));
  return { less, system, hook };
}
