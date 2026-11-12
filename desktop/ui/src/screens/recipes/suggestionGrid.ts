// The grid of the "Suitable for this PC" table, shared by the recipe rows and the recommendation's
// pairs: a table whose rows are `display: grid`, so that the line under each suggestion can span
// whatever columns a narrow window leaves. The window gives up Size below 1280 px and Format below
// 1100 px, as the list of models does (`ROW_COLUMN_HIDING`). The roles make it the table it looks like.
export const GRID =
  'grid grid-cols-[minmax(0,1fr)_88px_84px_minmax(220px,264px)_148px] max-[1279px]:grid-cols-[minmax(0,1fr)_88px_minmax(220px,264px)_148px] max-[1099px]:grid-cols-[minmax(0,1fr)_minmax(200px,264px)_148px]';
export const CELL = 'min-w-0 px-2 first:pl-4 last:pr-4';
