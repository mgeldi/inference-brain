// The shape of the page: the roles and the editor in the main column, the two cards of what an app
// does and what the switch rules are in the rail beside it. The table needs about 650 px for its five
// columns, so the rail goes under it below 1280 px of window (the smallest comfortable size), where the
// two cards sit side by side, and one above the other below 760 px.
export const LAYOUT = 'grid grid-cols-[minmax(0,1fr)_var(--ib-rail-w)] items-start gap-(--ib-gap) max-[1279px]:grid-cols-1';

/** The rail: two cards in a column, or side by side once the rail has moved under the table. */
export const RAIL = 'grid min-w-0 content-start gap-(--ib-gap) max-[1279px]:grid-cols-2 max-[759px]:grid-cols-1';

/** The element the editor card is, for the row menu that sends a person to it. */
export const EDITOR_ID = 'role-editor';
/** The model field of the editor (a select's trigger), which "Edit" in a row's menu focuses. */
export const MODEL_FIELD = `#${EDITOR_ID} [role="combobox"]`;
