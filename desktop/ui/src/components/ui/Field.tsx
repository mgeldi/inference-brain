import { CircleAlert, Minus, Plus, TriangleAlert } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import type { ComponentProps, KeyboardEvent, ReactNode } from 'react';
import { useId } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from './Icon';

export type MessageTone = 'neutral' | 'error' | 'warn';

const MESSAGE_ICON: Readonly<Record<MessageTone, LucideIcon | null>> = {
  neutral: null,
  error: CircleAlert,
  warn: TriangleAlert,
};

const MESSAGE_COLOR: Readonly<Record<MessageTone, string>> = {
  neutral: 'text-fg-3',
  error: 'text-bad-fg',
  warn: 'text-warn-fg',
};

interface FieldMessageProps {
  readonly tone?: MessageTone;
  readonly id?: string;
  readonly children: ReactNode;
  readonly className?: string;
}

/** Under a control, 12 / 18: names the problem and the fix. Errors carry `circle-alert`, warnings `triangle-alert`. */
export function FieldMessage({ tone = 'neutral', id, children, className }: FieldMessageProps) {
  const glyph = MESSAGE_ICON[tone];
  return (
    <span id={id} className={cn('flex items-start gap-1.5 text-xs', MESSAGE_COLOR[tone], className)}>
      {glyph === null ? null : <Icon icon={glyph} size={14} className="mt-0.5" />}
      <span>{children}</span>
    </span>
  );
}

/** What the control inside a `Field` needs to be wired to its label, hint and message. */
export interface FieldControlProps {
  readonly id: string;
  readonly 'aria-describedby': string | undefined;
  readonly 'aria-invalid': true | undefined;
}

interface FieldProps {
  readonly label: ReactNode;
  readonly hint?: ReactNode;
  /** A message under the control; an `error` tone marks the control invalid. */
  readonly message?: ReactNode;
  readonly tone?: MessageTone;
  readonly className?: string;
  /** Renders the control with the ids it needs. */
  readonly children: (control: FieldControlProps) => ReactNode;
}

/** Label above, hint under the label (2 px tighter), the control, then the message. */
export function Field({ label, hint, message, tone = 'neutral', className, children }: FieldProps) {
  const id = useId();
  const hintId = `${id}-hint`;
  const messageId = `${id}-message`;
  const described = [hint === undefined ? null : hintId, message === undefined ? null : messageId].filter(
    (entry): entry is string => entry !== null,
  );
  return (
    <div className={cn('grid min-w-0 gap-1.5', className)}>
      <label htmlFor={id} className="flex items-center gap-1.5 font-medium">
        {label}
      </label>
      {hint === undefined ? null : (
        <span id={hintId} className="-mt-0.5 text-xs text-fg-3">
          {hint}
        </span>
      )}
      {children({
        id,
        'aria-describedby': described.length === 0 ? undefined : described.join(' '),
        'aria-invalid': tone === 'error' ? true : undefined,
      })}
      {message === undefined ? null : (
        <FieldMessage id={messageId} tone={tone}>
          {message}
        </FieldMessage>
      )}
    </div>
  );
}

const CONTROL =
  'min-w-0 max-w-full rounded-md border border-line-field bg-field text-fg placeholder:text-fg-3 transition-[border-color,box-shadow] duration-(--ib-duration-fast) hover:border-line-hover focus-visible:border-iris focus-visible:shadow-field-halo focus-visible:outline-none aria-invalid:border-bad aria-invalid:focus-visible:border-bad aria-invalid:focus-visible:shadow-field-halo-bad disabled:cursor-not-allowed disabled:opacity-(--ib-disabled-opacity) read-only:border-dashed read-only:bg-transparent';

interface InputProps extends ComponentProps<'input'> {
  /** A literal the user copies or types exactly (path, port, id): Geist Mono. */
  readonly mono?: boolean;
  /** Tabular digits for numbers. */
  readonly numeric?: boolean;
  /** A Lucide icon inside the field, left. */
  readonly leading?: LucideIcon;
  /** 26 px with 12 px text: a field beside small segments (a toolbar). */
  readonly dense?: boolean;
}

export function Input({ mono = false, numeric = false, leading, dense = false, className, ...rest }: InputProps) {
  const field = (
    <input
      {...rest}
      className={cn(
        CONTROL,
        dense ? 'h-(--ib-h-sm) px-2 text-xs' : 'h-(--ib-h-md) px-2.5',
        mono && 'font-mono text-code',
        numeric && 'tabular-nums',
        leading !== undefined && (dense ? 'w-full pl-7' : 'w-full pl-8'),
        className,
      )}
    />
  );
  if (leading === undefined) return field;
  return (
    <span className="relative flex items-center">
      <Icon icon={leading} size={dense ? 14 : 16} className={cn('pointer-events-none absolute text-fg-3', dense ? 'left-2' : 'left-2.5')} />
      {field}
    </span>
  );
}

/** Raw arguments: a mono textarea with a vertical grip. */
export function Textarea({ className, ...rest }: ComponentProps<'textarea'>) {
  return (
    <textarea
      spellCheck={false}
      {...rest}
      className={cn(CONTROL, 'min-h-[76px] w-full resize-y rounded-lg px-3 py-2.5 font-mono text-code leading-(--ib-text-code--line-height)', className)}
    />
  );
}

interface StepperProps {
  readonly value: number;
  readonly min: number;
  readonly max?: number;
  readonly onValueChange: (value: number) => void;
  /** Names of the two buttons and of the value ("Fewer", "More", "Parallel slots"). */
  readonly labels: { readonly decrease: string; readonly increase: string; readonly value: string };
  readonly disabled?: boolean;
}

const STEP_BUTTON =
  'grid h-7 place-items-center rounded-sm text-fg-2 transition-colors duration-(--ib-duration-fast) hover:bg-hover hover:text-fg disabled:opacity-(--ib-disabled-opacity)';

/** `28 | 40 | 28`, 30 px high; a spin button with arrow-key stepping. The end button disables at the limit. */
export function Stepper({ value, min, max, onValueChange, labels, disabled = false }: StepperProps) {
  const clamp = (next: number) => Math.max(min, max === undefined ? next : Math.min(max, next));
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'ArrowUp') onValueChange(clamp(value + 1));
    else if (event.key === 'ArrowDown') onValueChange(clamp(value - 1));
    else if (event.key === 'Home') onValueChange(min);
    else if (event.key === 'End' && max !== undefined) onValueChange(max);
    else return;
    event.preventDefault();
  };
  return (
    <div className="inline-grid h-(--ib-h-md) grid-cols-[28px_40px_28px] items-center rounded-md border border-line-strong bg-surface-2 shadow-hi">
      <button
        type="button"
        aria-label={labels.decrease}
        disabled={disabled || value <= min}
        onClick={() => {
          onValueChange(clamp(value - 1));
        }}
        className={STEP_BUTTON}
      >
        <Icon icon={Minus} size={14} />
      </button>
      <div
        role="spinbutton"
        tabIndex={disabled ? -1 : 0}
        aria-label={labels.value}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={value}
        aria-disabled={disabled ? true : undefined}
        onKeyDown={disabled ? undefined : onKeyDown}
        className="grid h-7 place-items-center rounded-sm text-center font-medium tabular-nums"
      >
        {value}
      </div>
      <button
        type="button"
        aria-label={labels.increase}
        disabled={disabled || (max !== undefined && value >= max)}
        onClick={() => {
          onValueChange(clamp(value + 1));
        }}
        className={STEP_BUTTON}
      >
        <Icon icon={Plus} size={14} />
      </button>
    </div>
  );
}
