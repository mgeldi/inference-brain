// The four controls of the Simple view, in the order they are drawn. The Expert view (Task 12) adds
// below them and never moves them: its list of controls starts with this one, and a test pins that
// the page keeps these ids in this order in both views.

export const SIMPLE_CONTROLS = ['context', 'preset', 'vision', 'thinking'] as const;

export type SimpleControl = (typeof SIMPLE_CONTROLS)[number];

/** The id of a control's section in the page. */
export function controlId(control: SimpleControl): string {
  return `md-${control}`;
}
