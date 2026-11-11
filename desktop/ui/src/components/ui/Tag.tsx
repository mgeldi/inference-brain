import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';

interface TagProps extends ComponentProps<'span'> {
  /** Dashed and dimmed: the thing is not installed. */
  readonly missing?: boolean;
  /** Filled: the one "Recommended" of a list. Every other tag stays neutral. */
  readonly strong?: boolean;
  readonly children: ReactNode;
}

/** Quant, size, MoE, context and the engine badge are all tags: 20 px, hairline-strong, 12 / 500. */
export function Tag({ missing = false, strong = false, className, children, ...rest }: TagProps) {
  return (
    <span
      {...rest}
      className={cn(
        'inline-flex h-5 items-center gap-1 rounded-sm border px-1.5 text-xs leading-4 font-medium whitespace-nowrap',
        missing ? 'border-dashed border-line-strong text-fg-3' : strong ? 'border-transparent bg-primary text-on-primary' : 'border-line-strong text-fg-2',
        className,
      )}
    >
      {children}
    </span>
  );
}

/** A key cap. Key names come from i18n (`Strg` in German). */
export function Kbd({ className, children, ...rest }: ComponentProps<'kbd'>) {
  return (
    <kbd
      {...rest}
      className={cn(
        'inline-block min-w-[18px] rounded-sm border border-line-strong bg-surface-2 px-1 text-center font-sans text-2xs leading-4 whitespace-nowrap text-fg-2',
        className,
      )}
    >
      {children}
    </kbd>
  );
}

/** Marks a control that a raw argument overrides. */
export function OverrideBadge({ className, children, ...rest }: ComponentProps<'span'>) {
  return (
    <span
      {...rest}
      className={cn(
        'inline-flex h-[18px] items-center gap-1 rounded-sm bg-warn-soft px-1.5 text-2xs leading-4 font-medium whitespace-nowrap text-warn-fg',
        className,
      )}
    >
      {children}
    </span>
  );
}

/** "Sample data", "Estimate": a plain pill without a glyph, `fg-3`. */
export function PlainPill({ className, children, ...rest }: ComponentProps<'span'>) {
  return (
    <span
      {...rest}
      className={cn(
        'inline-flex h-[22px] items-center rounded-full border border-line-strong px-2 text-xs leading-4 font-medium whitespace-nowrap text-fg-3',
        className,
      )}
    >
      {children}
    </span>
  );
}
