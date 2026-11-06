import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Alignment of a column: numbers that sit in a column are right-aligned and tabular. */
export type Align = 'left' | 'right';

/**
 * The container of a list of things: `surface`, a hairline, radius 12, overflow hidden. The table
 * inside is a real `<table>`: a header row, group rows (`th scope="rowgroup"`) and data rows whose
 * name cell holds the one focusable button (it stretches over the whole row).
 */
export function TableFrame({ className, ...rest }: ComponentProps<'div'>) {
  return <div {...rest} className={cn('overflow-hidden rounded-xl border border-line bg-surface shadow-hi', className)} />;
}

export function Table({ className, ...rest }: ComponentProps<'table'>) {
  return <table {...rest} className={cn('w-full table-fixed border-separate border-spacing-0 text-left', className)} />;
}

interface ColumnsProps {
  /** One width per column: a CSS length, or `undefined` for a column that shares what is left. */
  readonly widths: readonly (string | undefined)[];
}

export function Columns({ widths }: ColumnsProps) {
  return (
    <colgroup>
      {widths.map((width, index) => (
        <col key={index} style={width === undefined ? undefined : { width }} />
      ))}
    </colgroup>
  );
}

interface HeadCellProps extends ComponentProps<'th'> {
  readonly align?: Align;
}

/** Header row: 34 px, `panel`, 12 `fg-3`; it may wrap to two lines in German. */
export function HeadCell({ align = 'left', className, ...rest }: HeadCellProps) {
  return (
    <th
      scope="col"
      {...rest}
      className={cn(
        'h-(--ib-row-head) border-b border-line bg-panel px-2 text-xs font-normal text-fg-3 first:pl-4 last:pr-4',
        align === 'right' && 'text-right',
        className,
      )}
    />
  );
}

interface GroupRowProps {
  readonly label: string;
  /** The count, in `fg-3`. */
  readonly count?: ReactNode;
  readonly columns: number;
}

/** A group header: 34 px, a mix of `panel` and `surface`, 12 / 500 `fg-2`. */
export function GroupRow({ label, count, columns }: GroupRowProps) {
  return (
    <tr>
      <th
        scope="rowgroup"
        colSpan={columns}
        className="h-(--ib-row-head) border-b border-line bg-[color-mix(in_srgb,var(--ib-panel)_50%,var(--ib-surface))] px-4 text-left text-xs font-medium text-fg-2"
      >
        <span className="inline-flex items-center gap-2">
          {label}
          {count === undefined ? null : <span className="font-normal text-fg-3 tabular-nums">{count}</span>}
        </span>
      </th>
    </tr>
  );
}

interface RowProps extends ComponentProps<'tr'> {
  /** The side panel for this row is open: `iris-soft`. */
  readonly selected?: boolean;
}

/** A data row: 52 px, hover wash, `iris-soft` while selected, and a focus ring inside the row. */
export function Row({ selected = false, className, ...rest }: RowProps) {
  return (
    <tr
      {...rest}
      aria-selected={selected ? true : undefined}
      className={cn(
        'group/row relative h-(--ib-row-list) transition-colors duration-(--ib-duration-fast) hover:bg-hover aria-selected:bg-iris-soft',
        className,
      )}
    />
  );
}

interface CellProps extends ComponentProps<'td'> {
  readonly align?: Align;
  /** Numbers in a column. */
  readonly numeric?: boolean;
  /** Secondary text: `fg-2`. */
  readonly muted?: boolean;
}

export function Cell({ align = 'left', numeric = false, muted = false, className, ...rest }: CellProps) {
  return (
    <td
      {...rest}
      className={cn(
        'border-b border-line px-2 first:pl-4 last:pr-4 group-last/row:border-b-0',
        align === 'right' && 'text-right',
        numeric && 'tabular-nums',
        muted && 'text-fg-2',
        className,
      )}
    />
  );
}

/** The footer of a list: 40 px, `panel`, the legend left and the scale note right. */
export function TableFooter({ className, ...rest }: ComponentProps<'div'>) {
  return (
    <div
      {...rest}
      className={cn('flex min-h-10 flex-wrap items-center gap-4 border-t border-line bg-panel px-4 text-xs text-fg-2', className)}
    />
  );
}
