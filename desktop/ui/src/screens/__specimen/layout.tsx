import { Fragment } from 'react';
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Prose with `code` spans: text between backticks is set in Geist Mono. */
export function Rich({ children }: { readonly children: string }) {
  return (
    <>
      {children.split('`').map((part, index) =>
        index % 2 === 1 ? (
          <Code key={index}>{part}</Code>
        ) : (
          <Fragment key={index}>{part}</Fragment>
        ),
      )}
    </>
  );
}

interface SectionProps {
  readonly id: string;
  readonly title: string;
  readonly lede: string;
  readonly children: ReactNode;
}

/** One section of the page: a 16 / 600 heading, one sentence, then the stages. */
export function Section({ id, title, lede, children }: SectionProps) {
  return (
    <section id={id} className="scroll-mt-16 pt-12">
      <h2 className="m-0 mb-1 text-lg font-semibold">{title}</h2>
      <p className="mb-5 max-w-[76ch] text-fg-2">
        <Rich>{lede}</Rich>
      </p>
      {children}
    </section>
  );
}

interface SubProps {
  readonly title: string;
  readonly note?: string;
  readonly first?: boolean;
}

/** A sub-heading with a one-line note beside it. */
export function Sub({ title, note, first = false }: SubProps) {
  return (
    <div className={cn('mb-3 flex flex-wrap items-baseline gap-x-3', first ? 'mt-0' : 'mt-8')}>
      <h3 className="m-0 flex-none text-sm font-semibold">{title}</h3>
      {note === undefined ? null : (
        <p className="m-0 text-xs text-fg-3">
          <Rich>{note}</Rich>
        </p>
      )}
    </div>
  );
}

interface StageProps extends ComponentProps<'div'> {
  /** The stage sits on the panel colour (a card-coloured stage is the default). */
  readonly onPanel?: boolean;
  /** No padding, content clipped: a table fills it. */
  readonly flush?: boolean;
}

/** The frame a specimen sits in: `surface` (or `panel`), a hairline, radius 12. */
export function Stage({ onPanel = false, flush = false, className, ...rest }: StageProps) {
  return (
    <div
      {...rest}
      className={cn(
        'min-w-0 rounded-xl border border-line shadow-hi',
        onPanel ? 'bg-panel' : 'bg-surface',
        flush ? 'overflow-hidden' : 'p-5',
        className,
      )}
    />
  );
}

export function Cap({ className, children, ...rest }: Omit<ComponentProps<'p'>, 'children'> & { readonly children: string }) {
  return (
    <p {...rest} className={cn('m-0 mt-2 text-xs text-fg-3', className)}>
      <Rich>{children}</Rich>
    </p>
  );
}

interface ColsProps extends ComponentProps<'div'> {
  readonly n?: 2 | 3;
}

/** Equal columns that stack on a narrow window. */
export function Cols({ n = 2, className, ...rest }: ColsProps) {
  return (
    <div
      {...rest}
      className={cn('grid items-start gap-5 [grid-template-columns:repeat(auto-fit,minmax(min(100%,var(--col-min,300px)),1fr))]', n === 3 && '[--col-min:260px]', className)}
    />
  );
}

export function RowFlex({ className, ...rest }: ComponentProps<'div'>) {
  return <div {...rest} className={cn('flex flex-wrap items-center gap-2.5', className)} />;
}

/** A mono literal inside prose. */
export function Code({ className, ...rest }: ComponentProps<'span'>) {
  return <span {...rest} className={cn('font-mono text-code', className)} />;
}

/** A documentation table: 34 px header on the panel, 12 / 500 `fg-3` heads, hairline rows. */
export function DocTable({ className, ...rest }: ComponentProps<'table'>) {
  return <table {...rest} className={cn('w-full border-collapse text-left', className)} />;
}

export function Th({ right = false, className, ...rest }: ComponentProps<'th'> & { readonly right?: boolean }) {
  return (
    <th
      scope="col"
      {...rest}
      className={cn('h-[34px] border-b border-line bg-panel px-3 text-xs font-medium whitespace-nowrap text-fg-3', right && 'text-right', className)}
    />
  );
}

export function Td({ right = false, note = false, className, ...rest }: ComponentProps<'td'> & { readonly right?: boolean; readonly note?: boolean }) {
  return (
    <td
      {...rest}
      className={cn(
        'border-b border-line px-3 py-[9px] align-middle group-last/tr:border-b-0',
        right && 'text-right tabular-nums',
        note && 'text-xs leading-[18px] text-fg-2',
        className,
      )}
    />
  );
}

export function Tr({ className, ...rest }: ComponentProps<'tr'>) {
  return <tr {...rest} className={cn('group/tr', className)} />;
}

export function GroupTr({ children, span }: { readonly children: ReactNode; readonly span: number }) {
  return (
    <tr>
      <th
        scope="rowgroup"
        colSpan={span}
        className="h-[34px] border-b border-line bg-[color-mix(in_srgb,var(--ib-panel)_50%,var(--ib-surface))] px-3 text-left text-xs font-medium text-fg-2"
      >
        {children}
      </th>
    </tr>
  );
}
