import type { ComponentProps } from 'react';

import { cn } from '../../lib/cn';

/**
 * A placeholder block in the shape of the content it stands for: one step above the surface,
 * pulsing 1.6 s (paused while the window is hidden, still under reduced motion). Hidden from
 * assistive technology; the region that holds it sets `aria-busy`.
 */
export function Skeleton({ className, ...rest }: ComponentProps<'span'>) {
  return <span aria-hidden="true" {...rest} className={cn('block animate-pulse rounded-sm bg-line', className)} />;
}
