import { Tooltip as Primitive } from 'radix-ui';
import type { ReactElement, ReactNode } from 'react';

import { Kbd } from './Tag';

/** 300 ms before a tooltip shows (DESIGN.md "Tooltip"). */
export const TOOLTIP_DELAY_MS = 300;

interface TooltipProps {
  readonly content: ReactNode;
  /** A key cap shown after the text. */
  readonly kbd?: ReactNode;
  readonly side?: 'top' | 'right' | 'bottom' | 'left';
  /** The element the tooltip describes; it must accept a ref and props. */
  readonly children: ReactElement;
}

/** Wraps the app once: the 300 ms delay is the one place it is set. */
export const TooltipProvider = Primitive.Provider;

/** `surface-2`, radius `md`, pop shadow, 12 / 16. Shown on hover after 300 ms and on focus. */
export function Tooltip({ content, kbd, side = 'top', children }: TooltipProps) {
  return (
    <Primitive.Root delayDuration={TOOLTIP_DELAY_MS}>
      <Primitive.Trigger asChild>{children}</Primitive.Trigger>
      <Primitive.Portal>
        <Primitive.Content
          side={side}
          sideOffset={6}
          className="z-(--ib-z-tooltip) max-w-[320px] rounded-md bg-surface-2 px-2 py-1.5 text-xs leading-4 text-fg shadow-pop data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-fast)_forwards] [overflow-wrap:anywhere]"
        >
          {content}
          {kbd === undefined ? null : <Kbd className="ml-1.5">{kbd}</Kbd>}
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}
