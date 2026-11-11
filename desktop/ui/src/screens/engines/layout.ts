// The widths at which the screen changes shape. They are window widths: the sidebar and the page's
// padding take a fixed share of them (the tokens of tokens.css rewrite the padding at 1440 and 1100).

/**
 * The table and the panel side by side from 1240 px of window (300 px of panel, 380 from 1440 px), one
 * above the other below that: a table narrower than about 570 px has no room for its status column.
 */
export const LAYOUT =
  'grid grid-cols-[minmax(0,1fr)_380px] items-start gap-(--ib-gap) max-[1439px]:grid-cols-[minmax(0,1fr)_300px] max-[1239px]:grid-cols-1';

/**
 * The "Runs on" column gives way first: below 1440 px of window the table has less than 700 px, and the
 * side panel says it too. The header, the `<col>` and the cells must all carry it.
 */
export const RUNS_ON_HIDING = 'max-[1439px]:hidden';
