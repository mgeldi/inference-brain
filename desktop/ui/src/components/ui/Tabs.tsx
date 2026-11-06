import { Tabs as Primitive } from 'radix-ui';
import type { ComponentProps } from 'react';

import { cn } from '../../lib/cn';

/** Radix Tabs: a view switch. Arrow keys move, Home and End jump. */
export const Tabs = Primitive.Root;
export const TabsContent = Primitive.Content;

type Variant = 'underline' | 'segmented';

const LIST: Readonly<Record<Variant, string>> = {
  // Simple / Expert: 36 px tabs, the selected one underlined 2 px in ink (not iris).
  underline: 'flex gap-0.5 border-b border-line',
  // Chart range and list filters: the small segmented control. Items take the room their labels
  // need (never stretched into equal columns, which drifts a count away from its word).
  segmented: 'inline-grid grid-flow-col auto-cols-auto rounded-md border border-line bg-surface-2 p-0.5',
};

const TRIGGER: Readonly<Record<Variant, string>> = {
  underline:
    'relative h-(--ib-h-lg) px-2.5 font-medium text-fg-3 transition-colors duration-(--ib-duration-fast) hover:text-fg-2 focus-visible:outline-offset-[-2px] data-[state=active]:text-fg data-[state=active]:after:absolute data-[state=active]:after:right-2.5 data-[state=active]:after:-bottom-px data-[state=active]:after:left-2.5 data-[state=active]:after:h-0.5 data-[state=active]:after:rounded-[2px] data-[state=active]:after:bg-fg data-[state=active]:after:content-[""]',
  segmented:
    'h-5 rounded-sm px-2 text-xs font-medium whitespace-nowrap text-fg-3 transition-colors duration-(--ib-duration-fast) hover:text-fg data-[state=active]:bg-panel data-[state=active]:text-fg data-[state=active]:shadow-seg',
};

interface TabsListProps extends ComponentProps<typeof Primitive.List> {
  readonly variant?: Variant;
  /** An underline list that sits on the page's own edge (a page head) instead of inside a 20 px panel. */
  readonly flush?: boolean;
}

export function TabsList({ variant = 'underline', flush = false, className, ...rest }: TabsListProps) {
  return (
    <Primitive.List {...rest} data-variant={variant} className={cn(LIST[variant], variant === 'underline' && !flush && 'px-5', className)} />
  );
}

interface TabsTriggerProps extends ComponentProps<typeof Primitive.Trigger> {
  readonly variant?: Variant;
}

export function TabsTrigger({ variant = 'underline', className, ...rest }: TabsTriggerProps) {
  return <Primitive.Trigger {...rest} className={cn(TRIGGER[variant], className)} />;
}
