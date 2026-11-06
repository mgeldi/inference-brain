import { Progress as Primitive } from 'radix-ui';

import { cn } from '../../lib/cn';
import { pct } from '../../lib/format';

interface ProgressProps {
  /** Percent, 0 to 100. */
  readonly value: number;
  /** The accessible name; percent and size are always written out next to the bar as text. */
  readonly label: string;
  readonly className?: string;
}

/** 4 px, neutral fill: progress is not a verdict. */
export function Progress({ value, label, className }: ProgressProps) {
  const clamped = Math.min(100, Math.max(0, value));
  return (
    <Primitive.Root
      value={clamped}
      aria-label={label}
      className={cn('h-1 overflow-hidden rounded-[2px] bg-mem-free', className)}
    >
      <Primitive.Indicator className="block h-full rounded-[2px] bg-fg-2" style={{ width: pct(clamped) }} />
    </Primitive.Root>
  );
}
