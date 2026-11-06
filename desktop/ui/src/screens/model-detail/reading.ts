// What a control that cannot be changed shows. A control shows the state its row really has, or it
// says it cannot tell: never the first option of its list, the smallest stop of its slider or the
// value its engine would fall back to. The type is the rule: a reading is `known` with the value,
// or `unknown`, and a component that draws a reading has to draw both. (A switch that is "on"
// because it has nothing to say is how a model without a picture reader once showed one.)

/** The state of a setting as far as the preview and the row say it. */
export type Reading<T> = { readonly kind: 'known'; readonly value: T } | { readonly kind: 'unknown' };

export const UNKNOWN: Reading<never> = { kind: 'unknown' };

export function known<T>(value: T): Reading<T> {
  return { kind: 'known', value };
}
