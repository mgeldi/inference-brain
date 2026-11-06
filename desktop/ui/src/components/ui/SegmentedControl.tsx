import { RadioGroup } from 'radix-ui';
import { useId } from 'react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Tooltip } from './Tooltip';

export interface SegmentOption<T extends string> {
  readonly value: T;
  readonly label: ReactNode;
  readonly disabled?: boolean;
  /** With `disabled`: why it cannot be chosen, in a tooltip (hover and focus of the segment's cell). */
  readonly hint?: string;
  /** With `tall`: the second line of the option, the value the choice stands for ("90 %"). */
  readonly valueText?: string;
  /**
   * With `valueText`: the tone of that line, for a value that warns — the memory a choice costs
   * (amber when the launch is tight, red when it does not fit). Colour is the third channel: the
   * number and the chip's tooltip state the same thing.
   */
  readonly tone?: 'tight' | 'nofit';
  /** With `valueText`: why that line says what it says, in one sentence (the reason for a dash). */
  readonly valueTitle?: string;
}

interface SegmentedControlProps<T extends string> {
  /** The accessible name of the group. */
  readonly label: string;
  readonly options: readonly SegmentOption<T>[];
  readonly value: T;
  readonly onValueChange: (value: T) => void;
  /** `md` is 30 px in total, `sm` 26 px (card headers and filters). */
  readonly size?: 'md' | 'sm';
  /** Full width, equal columns. */
  readonly block?: boolean;
  /** With `block`: `content` gives each segment the room its label needs and shares the rest, instead of equal columns. */
  readonly sizing?: 'equal' | 'content';
  /** Two lines per option: the label over the value it stands for (the window's size over its %). */
  readonly tall?: boolean;
  readonly disabled?: boolean;
  /** Draws this segment as focused without moving focus (the specimen). */
  readonly forceFocus?: T;
  readonly className?: string;
}

const TRACK = {
  md: 'rounded-lg',
  sm: 'rounded-md',
} as const;

const ITEM = {
  md: 'h-6 rounded-md px-2.5 text-fg-2 hover:text-fg data-[state=checked]:text-fg',
  sm: 'h-5 rounded-sm px-2 text-xs text-fg-3 hover:text-fg data-[state=checked]:text-fg',
} as const;

const VALUE_TONE: Readonly<Record<'quiet' | 'tight' | 'nofit', string>> = {
  quiet: 'text-xs font-normal text-fg-3 tabular-nums',
  tight: 'text-xs font-normal text-warn-fg tabular-nums',
  nofit: 'text-xs font-normal text-bad-fg tabular-nums',
};

/** The option of a two-line segment: the label over its value line, the cell grown to hold both. */
const ITEM_TALL =
  'flex-col gap-0 rounded-md px-3 py-1 text-fg-2 hover:text-fg data-[state=checked]:text-fg';

/**
 * Picks one value: a radio group whose arrow keys move and select, Home and End jump. The
 * selected segment is the raised `panel`. Labels never truncate; when a locale cannot fit them the
 * caller swaps this for a `Select` at that width.
 */
export function SegmentedControl<T extends string>({
  label,
  options,
  value,
  onValueChange,
  size = 'md',
  block = false,
  sizing = 'equal',
  tall = false,
  disabled = false,
  forceFocus,
  className,
}: SegmentedControlProps<T>) {
  const hints = useId();
  return (
    <RadioGroup.Root
      aria-label={label}
      value={value}
      disabled={disabled}
      orientation="horizontal"
      onValueChange={(next) => {
        const chosen = options.find((option) => option.value === next);
        if (chosen !== undefined) onValueChange(chosen.value);
      }}
      onKeyDownCapture={(event) => {
        // Arrow keys choose by themselves (Radix); Home and End jump to an end *and* choose, as
        // DESIGN.md "Segmented control" says.
        if (event.key !== 'Home' && event.key !== 'End') return;
        const enabled = options.filter((option) => option.disabled !== true);
        const target = event.key === 'Home' ? enabled[0] : enabled[enabled.length - 1];
        if (target === undefined) return;
        event.preventDefault();
        event.stopPropagation();
        onValueChange(target.value);
        for (const item of event.currentTarget.querySelectorAll<HTMLElement>('[role="radio"]')) {
          if (item.getAttribute('value') === target.value) item.focus();
        }
      }}
      className={cn(
        'grid-flow-col gap-0 border border-line bg-surface-2 p-0.5',
        sizing === 'content' ? 'auto-cols-auto' : 'auto-cols-fr',
        block ? 'grid w-full' : 'inline-grid',
        TRACK[size],
        disabled && 'opacity-(--ib-disabled-opacity)',
        className,
      )}
    >
      {options.map((option) => {
        const hinted = option.hint !== undefined && option.disabled === true;
        const hintId = `${hints}-${option.value}`;
        const item = (
          <RadioGroup.Item
            key={option.value}
            value={option.value}
            disabled={option.disabled}
            aria-describedby={hinted ? hintId : undefined}
            data-ib-force={forceFocus === option.value ? 'focus' : undefined}
            className={cn(
              'font-medium whitespace-nowrap transition-colors duration-(--ib-duration-fast) disabled:opacity-(--ib-disabled-opacity) data-[state=checked]:bg-panel data-[state=checked]:shadow-seg',
              tall ? ITEM_TALL : ITEM[size],
              option.hint !== undefined && option.disabled === true && 'pointer-events-none w-full',
            )}
          >
            {option.valueText === undefined ? (
              option.label
            ) : (
              <span className="grid justify-items-center gap-0">
                <span>{option.label}</span>
                <span className={VALUE_TONE[option.tone ?? 'quiet']} title={option.valueTitle}>
                  {option.valueText}
                </span>
              </span>
            )}
          </RadioGroup.Item>
        );
        // A disabled segment takes no pointer events, so the cell around it carries the tooltip; a
        // screen reader reads the same words as the segment's description.
        return hinted ? (
          <Tooltip key={option.value} content={option.hint}>
            <span className="grid">
              {item}
              <span id={hintId} className="sr-only">
                {option.hint}
              </span>
            </span>
          </Tooltip>
        ) : (
          item
        );
      })}
    </RadioGroup.Root>
  );
}
