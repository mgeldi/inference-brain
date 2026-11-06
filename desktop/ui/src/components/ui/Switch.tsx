import { Switch as Primitive } from 'radix-ui';
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';

interface SwitchProps extends Omit<ComponentProps<typeof Primitive.Root>, 'children'> {
  /** The visible label, to the right; it is part of the hit target. */
  readonly label?: ReactNode;
  /** Required when there is no visible label. */
  readonly ariaLabel?: string;
}

/**
 * A setting that applies at once: track 28 x 16, a white 12 px thumb, iris when on. If it needs a
 * Save it is a checkbox.
 */
export function Switch({ label, ariaLabel, className, ...rest }: SwitchProps) {
  const track = (
    <Primitive.Root
      aria-label={ariaLabel}
      {...rest}
      className={cn(
        'relative h-4 w-7 flex-none rounded-full bg-line-field transition-colors duration-(--ib-duration-fast) group-hover/switch:bg-line-hover hover:bg-line-hover data-[state=checked]:bg-iris data-[state=checked]:group-hover/switch:bg-[color-mix(in_srgb,var(--ib-iris)_85%,var(--ib-fg))] data-[state=checked]:hover:bg-[color-mix(in_srgb,var(--ib-iris)_85%,var(--ib-fg))] focus-visible:outline-offset-2 disabled:opacity-(--ib-disabled-opacity)',
        label === undefined && className,
      )}
    >
      <Primitive.Thumb className="absolute top-0.5 left-0.5 block size-3 rounded-full bg-white shadow-thumb transition-transform duration-(--ib-duration-fast) ease-out data-[state=checked]:translate-x-3" />
    </Primitive.Root>
  );
  if (label === undefined) return track;
  return (
    <label
      aria-disabled={rest.disabled === true ? true : undefined}
      className={cn('group/switch inline-flex items-center gap-2.5', rest.disabled === true ? 'cursor-not-allowed' : 'cursor-pointer', className)}
    >
      {track}
      <span className={rest.disabled === true ? 'opacity-(--ib-disabled-opacity)' : undefined}>{label}</span>
    </label>
  );
}
