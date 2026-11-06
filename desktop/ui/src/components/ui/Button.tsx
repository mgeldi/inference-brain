import type { LucideIcon } from 'lucide-react';
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { StateGlyph } from '../state/StateGlyph';
import { Icon } from './Icon';
import { Tooltip } from './Tooltip';

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger';
export type ButtonSize = 'sm' | 'md' | 'lg';

const VARIANT: Readonly<Record<ButtonVariant, string>> = {
  primary:
    'bg-primary text-on-primary hover:bg-primary-hover active:bg-[color-mix(in_srgb,var(--ib-primary)_76%,var(--ib-ground))]',
  secondary:
    'border-line-strong bg-surface-2 shadow-hi hover:border-line-hover active:shadow-none active:[background-image:linear-gradient(var(--ib-press),var(--ib-press))]',
  ghost: 'text-fg-2 hover:bg-hover hover:text-fg active:bg-press active:text-fg',
  danger:
    'border-line-strong bg-surface-2 text-bad-fg shadow-hi hover:border-[color-mix(in_srgb,var(--ib-bad)_40%,transparent)] hover:bg-bad-soft active:border-[color-mix(in_srgb,var(--ib-bad)_60%,transparent)] active:bg-bad-soft',
};

const SIZE: Readonly<Record<ButtonSize, string>> = {
  sm: 'h-(--ib-h-sm) px-2.5 text-xs',
  md: 'h-(--ib-h-md) px-3',
  lg: 'h-(--ib-h-lg) gap-2 px-4',
};

interface ButtonProps extends ComponentProps<'button'> {
  readonly variant?: ButtonVariant;
  readonly size?: ButtonSize;
  /** A leading Lucide icon (16 px, 14 in the small size). */
  readonly icon?: LucideIcon;
  /** The leading icon becomes the loading glyph; label and width stay. */
  readonly busy?: boolean;
  /** A key cap after the label. */
  readonly kbd?: ReactNode;
}

/**
 * Ink, not colour: primary is the strongest button and there is one per view. Danger keeps its
 * meaning in the text colour. Disabled stays in place at 45 %.
 */
export function Button({
  variant = 'secondary',
  size = 'md',
  icon,
  busy = false,
  kbd,
  type = 'button',
  className,
  children,
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      aria-busy={busy ? true : undefined}
      {...rest}
      className={cn(
        'inline-flex items-center justify-center gap-1.5 rounded-md border border-transparent font-medium whitespace-nowrap transition-colors duration-(--ib-duration-fast) disabled:opacity-(--ib-disabled-opacity) aria-busy:cursor-progress',
        VARIANT[variant],
        SIZE[size],
        className,
      )}
    >
      {busy ? <StateGlyph name="loading" color="current" /> : icon === undefined ? null : <Icon icon={icon} size={size === 'sm' ? 14 : 16} />}
      {children}
      {kbd === undefined ? null : (
        <span className="ml-0.5 [&_kbd]:border-[color-mix(in_srgb,currentColor_25%,transparent)] [&_kbd]:bg-transparent [&_kbd]:text-inherit [&_kbd]:opacity-70">
          {kbd}
        </span>
      )}
    </button>
  );
}

interface IconButtonProps extends Omit<ComponentProps<'button'>, 'aria-label' | 'children'> {
  readonly icon: LucideIcon;
  /** The accessible name, and the tooltip. Required: an icon alone names nothing. */
  readonly label: string;
  /** 30 px by default, 26 px in dense rows and toasts. */
  readonly dense?: boolean;
  /** The icon gets 14 px (inside a toast or a dense row). */
  readonly small?: boolean;
  /** The icon is `good`: a copy that just went through. */
  readonly done?: boolean;
  /** A toggle icon button: sets `aria-pressed`. */
  readonly pressed?: boolean;
  /** Shows the label as a tooltip (default). Turn it off where a parent already shows one. */
  readonly tip?: boolean;
}

/** A square icon-only button with an `aria-label` and a tooltip. */
export function IconButton({
  icon,
  label,
  dense = false,
  small = false,
  done = false,
  pressed,
  tip = true,
  type = 'button',
  className,
  ...rest
}: IconButtonProps) {
  const button = (
    <button
      type={type}
      aria-label={label}
      aria-pressed={pressed}
      {...rest}
      className={cn(
        'inline-grid flex-none place-items-center rounded-md transition-colors duration-(--ib-duration-fast) hover:bg-hover hover:text-fg active:bg-press active:text-fg disabled:opacity-(--ib-disabled-opacity)',
        dense ? 'size-(--ib-h-sm)' : 'size-(--ib-h-md)',
        done ? 'text-good' : pressed === true ? 'text-fg' : 'text-fg-2',
        className,
      )}
    >
      <Icon icon={icon} size={small || dense ? 14 : 16} />
    </button>
  );
  return tip ? <Tooltip content={label}>{button}</Tooltip> : button;
}
