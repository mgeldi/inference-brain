// Sections of the model page that a step of the memory slider does not touch, and those that its
// answer does not. A step moves a few figures of the page (`STEPPING`): the memory staged and what is
// worked out from it. The answers of the library, which arrive a moment after the last step, move a
// few more (`ANSWERED`): the preview in view, the rail worked out from it, what says that it is on its
// way, and the prices of the options. Every other part of `detail` is the same object it was (`useModelDetail`, `stable.ts`),
// so a section that reads only those is drawn again when one of them changes, not for every step and
// not for the answer: dragging the slider draws the slider, the figures under it and the bar, not the
// Expert rows, the head or the rail; the answer draws the figures it carries, not the rest.
//
// The type is the rule. A section is declared with `detail: Settled` (neither kind of field), with
// `detail: Answering<'rail' | 'pending'>` (those answered fields too, and the memo says which: the
// rail) or with the whole `ModelDetail` (a section that shows the staged memory, drawn as often as the
// page is). A field a section may not read is not in its type, so reading one is a compile error and
// not a view that stays behind.
import { memo, useRef, type MemoExoticComponent, type ReactNode } from 'react';

import type { ModelDetail } from './useModelDetail';

/** The fields of `ModelDetail` that move with the memory the slider is at. */
export const STEPPING = ['staged', 'edits', 'unset', 'exact', 'contextIndex', 'memoryNote'] as const satisfies readonly (keyof ModelDetail)[];

/**
 * The fields of `ModelDetail` that move when the answers of the library arrive for the memory the
 * slider was left at: the preview in view, what is worked out from it, whether it is on its way, and
 * the prices of the options (asked for in the same breath, `useOptionCosts`).
 */
export const ANSWERED = ['shown', 'rail', 'ramBase', 'pending', 'error', 'followers', 'extended', 'memoryFix', 'costs'] as const satisfies readonly (keyof ModelDetail)[];

/** The names of the fields the answers move. */
export type Answered = (typeof ANSWERED)[number];

/** The page's state without what a step of the slider moves and without what the answers of the library move. */
export type Settled = Omit<ModelDetail, (typeof STEPPING)[number] | Answered>;

/** The settled state of the page and the answered fields `Name`: what a section reads that shows those figures. */
export type Answering<Name extends Answered> = Settled & Pick<ModelDetail, Name>;

const NOT_SETTLED_NAMES: ReadonlySet<string> = new Set([...STEPPING, ...ANSWERED]);

/** The names of the fields of `detail` that `left` does not leave out. */
function namesOf(detail: object, left: ReadonlySet<string>): readonly string[] {
  return Object.keys(detail).filter((name) => !left.has(name));
}

/** Whether `a` and `b` have the same fields, those of `left` apart, each the same object. */
function sameFields(a: object, b: object, left: ReadonlySet<string>): boolean {
  const names = namesOf(b, left);
  return namesOf(a, left).length === names.length && names.every((name) => Object.is(Reflect.get(a, name), Reflect.get(b, name)));
}

/** Whether `before` and `after` are the same in every prop but `detail`, and in every field of `detail` but those of `left`. */
function sameProps(before: { readonly detail: object }, after: { readonly detail: object }, left: ReadonlySet<string>): boolean {
  const props = Object.keys(after).filter((name) => name !== 'detail');
  const same = Object.keys(before).length === props.length + 1 && props.every((name) => Object.is(Reflect.get(before, name), Reflect.get(after, name)));
  return same && sameFields(before.detail, after.detail, left);
}

/** Whether `before` and `after` are the same in every prop but `detail`, and in every field of `detail` a step and its answer do not move. */
export function sameSettled(before: { readonly detail: Settled }, after: { readonly detail: Settled }): boolean {
  return sameProps(before, after, NOT_SETTLED_NAMES);
}

/** The comparison of a section that reads the answered fields `names` and the settled ones: the other answered fields and the stepping ones leave it as it was. */
export function sameAnswering<Name extends Answered>(names: readonly Name[]): (before: { readonly detail: Answering<Name> }, after: { readonly detail: Answering<Name> }) => boolean {
  const left: ReadonlySet<string> = new Set<string>([...STEPPING, ...ANSWERED.filter((answered) => !names.some((name) => name === answered))]);
  return (before, after) => sameProps(before, after, left);
}

/** A section that reads only what neither a step of the slider nor the answers of the library move: it is drawn for neither. */
export function settled<Props extends { readonly detail: Settled }>(Section: (props: Props) => ReactNode): MemoExoticComponent<(props: Props) => ReactNode> {
  return memo(Section, sameSettled);
}

/** A section that shows the answered fields `names` and nothing a step moves: it is drawn for those answers, and not for a step or for another answer. */
export function answering<Name extends Answered, Props extends { readonly detail: Answering<Name> }>(
  names: readonly Name[],
  Section: (props: Props) => ReactNode,
): MemoExoticComponent<(props: Props) => ReactNode> {
  return memo(Section, sameAnswering(names));
}

/**
 * `detail` without its stepping and answered fields, as one object that stays the same while none of
 * the others changes. A part of the page that is built from it (the Expert view's rows) is built when
 * something but the memory and its answer moves, and its sections are handed it without drawing again
 * for a step or for the answer. The fields are really gone from the copy, so a read of one gives
 * nothing, not a stale value.
 */
export function useSettled(detail: ModelDetail): Settled {
  const kept = useRef<Settled | null>(null);
  if (kept.current !== null && sameFields(kept.current, detail, NOT_SETTLED_NAMES)) return kept.current;
  const next = Object.fromEntries(namesOf(detail, NOT_SETTLED_NAMES).map((name) => [name, Reflect.get(detail, name)])) as unknown as Settled;
  kept.current = next;
  return next;
}

/** The fields `keys` of `source`, as one object that stays the same while each of them is the same object: what is built from it is not built for a change of any other field. */
export function usePicked<Source extends object, Key extends keyof Source>(source: Source, keys: readonly Key[]): Pick<Source, Key> {
  const kept = useRef<Pick<Source, Key> | null>(null);
  const before = kept.current;
  if (before !== null && keys.every((key) => Object.is(before[key], source[key]))) return before;
  const next = Object.fromEntries(keys.map((key) => [key, source[key]])) as Pick<Source, Key>;
  kept.current = next;
  return next;
}
