// Sections of the model page that a step of the memory slider does not touch. A step moves a few
// figures of the page (`STEPPING`): the memory staged and what is worked out from it. Every other
// part of `detail` is the same object it was (`useModelDetail`, `stable.ts`), so a section that reads
// only those is drawn again when one of them changes, not for every step: dragging the slider
// draws the slider, the figures under it and the bar, not the Expert rows, the head or the rail.
//
// The type is the rule. A section of this kind is declared with `detail: Settled`, which has no
// stepping field, so reading one is a compile error and not a view that stays behind. A section
// that does show the staged memory takes the whole `ModelDetail` and is drawn as often as the
// page is.
import { memo, useRef, type MemoExoticComponent, type ReactNode } from 'react';

import type { ModelDetail } from './useModelDetail';

/** The fields of `ModelDetail` that move with the memory the slider is at. */
export const STEPPING = ['staged', 'edits', 'unset', 'exact', 'contextIndex', 'memoryNote'] as const satisfies readonly (keyof ModelDetail)[];

/** The page's state without what a step of the slider moves. */
export type Settled = Omit<ModelDetail, (typeof STEPPING)[number]>;

const STEPPING_NAMES: ReadonlySet<string> = new Set(STEPPING);

/** The names of the fields a step leaves where they were. */
function settledNames(detail: object): readonly string[] {
  return Object.keys(detail).filter((name) => !STEPPING_NAMES.has(name));
}

/** Whether `a` and `b` have the same fields, a step's apart, each the same object. */
function sameSettledFields(a: object, b: object): boolean {
  const names = settledNames(b);
  return settledNames(a).length === names.length && names.every((name) => Object.is(Reflect.get(a, name), Reflect.get(b, name)));
}

/** Whether `before` and `after` are the same in every prop but `detail`, and in every field of `detail` a step does not move. */
export function sameSettled(before: { readonly detail: Settled }, after: { readonly detail: Settled }): boolean {
  const props = Object.keys(after).filter((name) => name !== 'detail');
  const same = Object.keys(before).length === props.length + 1 && props.every((name) => Object.is(Reflect.get(before, name), Reflect.get(after, name)));
  return same && sameSettledFields(before.detail, after.detail);
}

/** A section that reads only what a step of the slider leaves where it was: it is not drawn for a step. */
export function settled<Props extends { readonly detail: Settled }>(Section: (props: Props) => ReactNode): MemoExoticComponent<(props: Props) => ReactNode> {
  return memo(Section, sameSettled);
}

/**
 * `detail` without its stepping fields, as one object that stays the same while none of the others
 * changes. A part of the page that is built from it (the Expert view's rows) is built when something
 * but the memory moves, and its sections are handed it without drawing again for a step. The fields
 * are really gone from the copy, so a read of one gives nothing, not a stale value.
 */
export function useSettled(detail: ModelDetail): Settled {
  const kept = useRef<Settled | null>(null);
  if (kept.current !== null && sameSettledFields(kept.current, detail)) return kept.current;
  const next = Object.fromEntries(settledNames(detail).map((name) => [name, Reflect.get(detail, name)])) as unknown as Settled;
  kept.current = next;
  return next;
}
