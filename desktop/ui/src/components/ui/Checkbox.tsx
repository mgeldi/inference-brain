import { Check } from 'lucide-react';
import { Checkbox as Primitive } from 'radix-ui';
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from './Icon';

interface CheckboxProps extends Omit<ComponentProps<typeof Primitive.Root>, 'children'> {
  readonly label: ReactNode;
}

/** For a setting that needs a Save (the switch is for what applies at once). */
export function Checkbox({ label, className, ...rest }: CheckboxProps) {
  return (
    <label
      aria-disabled={rest.disabled === true ? true : undefined}
      className={cn('inline-flex items-center gap-2', rest.disabled === true ? 'cursor-not-allowed opacity-(--ib-disabled-opacity)' : 'cursor-pointer', className)}
    >
      <Primitive.Root
        {...rest}
        className="grid size-4 flex-none place-items-center rounded-sm border border-line-field bg-field text-on-primary transition-colors duration-(--ib-duration-fast) hover:border-line-hover data-[state=checked]:border-primary data-[state=checked]:bg-primary"
      >
        <Primitive.Indicator>
          <Icon icon={Check} size={12} />
        </Primitive.Indicator>
      </Primitive.Root>
      {label}
    </label>
  );
}
