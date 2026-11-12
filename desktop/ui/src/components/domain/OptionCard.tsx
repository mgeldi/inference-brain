import { RadioGroup } from 'radix-ui';
import type { ComponentProps, ReactNode } from 'react';
import { useId } from 'react';

import { cn } from '../../lib/cn';
import { Why } from './ReasonBlock';

/** A radio group of option cards (the preflight dialog, the wizard). */
export function OptionGroup({ label, className, ...rest }: ComponentProps<typeof RadioGroup.Root> & { readonly label: string }) {
  return <RadioGroup.Root aria-label={label} {...rest} className={cn('grid gap-2', className)} />;
}

interface OptionCardProps {
  readonly value: string;
  readonly title: string;
  /** The measure or verdict at the right (a glyph and "Fits, 1.2 GB free"). */
  readonly aside?: ReactNode;
  /** One or two lines that say what choosing it does. */
  readonly description?: ReactNode;
  /** Tags under the description. */
  readonly tags?: ReactNode;
  /**
   * A full-width line at the foot of the card: the verdict of the option with its measure (the
   * preset cards). It keeps its full strength when the card is dimmed, because the reason it
   * states is what a person came to read.
   */
  readonly footer?: ReactNode;
  /** `roomy` is the wizard's choice (14 / 16 padding, radius 12); `compact` is a dialog's option. */
  readonly density?: 'compact' | 'roomy';
  /** The reason it cannot be chosen; setting it disables the card and shows the reason beside it. */
  readonly whyNot?: ReactNode;
  readonly whyNotLead?: ReactNode;
  /**
   * The card cannot be chosen, with no line beside it: its `footer` states the reason (a preset
   * whose memory does not fit the card). The name, what it sets and the radio dim; the foot does
   * not, and stays readable to the end.
   */
  readonly disabled?: boolean;
  readonly className?: string;
  /** The id of a notice beside the card that describes it, for a card that is not locked. */
  readonly describedBy?: string;
}

const DENSITY = {
  compact: 'rounded-lg px-3 py-2.5 gap-x-2.5',
  roomy: 'rounded-xl px-4 py-3.5 gap-x-3',
} as const;

/**
 * A choice drawn as a card with a radio: iris border at 55 % and an `iris-soft` wash while chosen.
 * Arrow keys move and choose inside the group. A locked option keeps its place, dims, and gives
 * its reason in words (`LockedOption`); a card whose own foot states why it cannot be chosen dims
 * only its name and what it sets (`disabled`), so the reason stays readable.
 */
export function OptionCard({ value, title, aside, description, tags, footer, density = 'compact', whyNot, whyNotLead, disabled = false, className, describedBy }: OptionCardProps) {
  const locked = whyNot !== undefined;
  const dimmed = locked || disabled;
  const whyId = useId();
  return (
    <div className="grid">
      <RadioGroup.Item
        value={value}
        disabled={dimmed}
        aria-describedby={locked ? whyId : describedBy}
        className={cn(
          'group/option grid w-full grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-y-0.5 border border-line bg-surface text-left shadow-hi transition-colors duration-(--ib-duration-fast) hover:border-line-strong data-[state=checked]:border-[color-mix(in_srgb,var(--ib-iris)_55%,transparent)] data-[state=checked]:bg-[image:linear-gradient(var(--ib-iris-soft),var(--ib-iris-soft))] focus-visible:outline-offset-1',
          DENSITY[density],
          locked && 'cursor-not-allowed [&>*]:opacity-(--ib-disabled-opacity) hover:border-line',
          disabled && !locked && 'cursor-not-allowed hover:border-line',
          className,
        )}
      >
        <span
          aria-hidden="true"
          className={cn('mt-[3px] grid size-3.5 place-items-center rounded-full border border-line-field group-data-[state=checked]/option:border-iris', disabled && !locked && 'opacity-(--ib-disabled-opacity)')}
        >
          <RadioGroup.Indicator className="size-1.5 rounded-full bg-iris" />
        </span>
        <b className={cn('font-medium', density === 'roomy' && 'text-md', disabled && !locked && 'opacity-(--ib-disabled-opacity)')}>{title}</b>
        <span className="inline-flex items-center gap-1.5 text-xs whitespace-nowrap text-fg-2">{aside}</span>
        {description === undefined ? null : (
          <span className={cn('col-[2/4] text-xs leading-[18px]', density === 'roomy' ? 'text-fg-2' : 'text-fg-3', disabled && !locked && 'opacity-(--ib-disabled-opacity)')}>
            {description}
          </span>
        )}
        {tags === undefined ? null : <span className={cn('col-[2/4] mt-2 flex flex-wrap gap-1.5', disabled && !locked && 'opacity-(--ib-disabled-opacity)')}>{tags}</span>}
        {footer === undefined ? null : <span className="col-[1/4] mt-2 flex items-center gap-2">{footer}</span>}
      </RadioGroup.Item>
      {locked ? <Why id={whyId} lead={whyNotLead} className="mt-1.5 ml-[26px]">{whyNot}</Why> : null}
    </div>
  );
}

/** An option that cannot be chosen, with the reason next to it: the same card, locked. */
export function LockedOption(props: Omit<OptionCardProps, 'whyNot'> & { readonly why: ReactNode }) {
  const { why, ...rest } = props;
  return <OptionCard {...rest} whyNot={why} />;
}
