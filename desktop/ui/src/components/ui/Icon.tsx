import type { LucideIcon } from 'lucide-react';

import { cn } from '../../lib/cn';

/** The four sizes of DESIGN.md "Iconography": inside pills and tags, dense rows and menus, default, empty states. */
export type IconSize = 12 | 14 | 16 | 20;

interface IconProps {
  readonly icon: LucideIcon;
  readonly size?: IconSize;
  readonly className?: string;
}

/**
 * The one way to draw a Lucide icon: an 1.5 px stroke that does not scale with the icon (`nonScalingStroke`, which replaces the deprecated `absoluteStrokeWidth`) at every size, `currentColor`, and
 * hidden from assistive technology (the control or the text beside it carries the name).
 */
export function Icon({ icon: Glyph, size = 16, className }: IconProps) {
  return <Glyph size={size} strokeWidth={1.5} nonScalingStroke aria-hidden="true" className={cn('flex-none', className)} />;
}
