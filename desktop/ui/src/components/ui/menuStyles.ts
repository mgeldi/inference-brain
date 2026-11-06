// The classes of a menu, shared by the Select content and by the static menu the specimen draws.

/** A menu or select content: 4 px padding, `surface-2`, radius 8, the pop shadow. */
export const MENU_PANEL = 'rounded-lg bg-surface-2 p-1 shadow-pop';
/** An item: 30 px, radius 6, highlighted `press`, disabled at 45 %. */
export const MENU_ITEM =
  'flex h-(--ib-h-md) w-full items-center gap-2 rounded-md px-2 text-left text-fg outline-none data-[highlighted]:bg-press data-[disabled]:opacity-(--ib-disabled-opacity)';
export const MENU_GROUP_LABEL = 'px-2 pt-1.5 pb-1 text-xs font-medium text-fg-3';
/** A separator runs edge to edge. */
export const MENU_SEPARATOR = '-mx-1 my-1 h-px bg-line-strong';
export const MENU_META = 'ml-auto text-xs text-fg-3';
/**
 * The note at the foot of a menu, under a line: the one line that explains the entry a person is on.
 * `fg-2`, not `fg-3`: it is the text that says what a choice does, and it is small.
 */
export const MENU_NOTE = 'mt-1 border-t border-line px-2 pt-1.5 pb-1 text-xs leading-4 font-normal text-fg-2';
