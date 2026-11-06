import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** `surface`, a hairline, the top highlight, radius 12. A card has one job and never holds a card. */
export function Card({ className, ...rest }: ComponentProps<'section'>) {
  return <section {...rest} className={cn('min-w-0 rounded-xl border border-line bg-surface shadow-hi', className)} />;
}

interface CardHeaderProps {
  readonly title: ReactNode;
  /** Right-aligned meta (12 `fg-3`) or a small control. */
  readonly meta?: ReactNode;
  readonly level?: 2 | 3 | 4;
  readonly className?: string;
}

/** 44 px, the title in 13 / 600, a hairline below. */
export function CardHeader({ title, meta, level = 3, className }: CardHeaderProps) {
  const Heading = level === 2 ? 'h2' : level === 3 ? 'h3' : 'h4';
  return (
    <div className={cn('flex h-(--ib-row-kv) items-center gap-2.5 border-b border-line px-4', className)}>
      <Heading className="m-0 text-sm font-semibold">{title}</Heading>
      {meta === undefined ? null : <div className="ml-auto flex items-center gap-2 text-xs text-fg-3">{meta}</div>}
    </div>
  );
}

export function CardBody({ className, ...rest }: ComponentProps<'div'>) {
  return <div {...rest} className={cn('p-4', className)} />;
}
