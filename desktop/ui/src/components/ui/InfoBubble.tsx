import { Info } from 'lucide-react';
import { Popover } from 'radix-ui';
import type { ReactNode } from 'react';

import { Icon } from './Icon';

interface InfoBubbleProps {
  /** The accessible name of the 16 px button ("What is context?"). */
  readonly label: string;
  /** One plain-language explanation of one setting; no links. */
  readonly children: ReactNode;
}

/** A focusable `info` button that opens a 260 px bubble. */
export function InfoBubble({ label, children }: InfoBubbleProps) {
  return (
    <Popover.Root>
      <Popover.Trigger
        aria-label={label}
        className="inline-grid size-4 place-items-center rounded-full text-fg-3 transition-colors duration-(--ib-duration-fast) hover:text-fg-2"
      >
        <Icon icon={Info} size={14} />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          side="top"
          sideOffset={6}
          className="z-(--ib-z-popover) w-[260px] rounded-md bg-surface-2 px-2.5 py-2 text-xs leading-[18px] text-fg-2 shadow-pop"
        >
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
