import { Slider as Primitive } from 'radix-ui';
import type { KeyboardEvent, ReactNode } from 'react';
import { useId, useRef } from 'react';

import { cn } from '../../lib/cn';
import { OverrideBadge } from './Tag';

export interface SliderStop {
  /** The tick label under the stop ("128K"). */
  readonly label: string;
  /** What a screen reader hears for the stop ("128K tokens"). */
  readonly valueText: string;
  /**
   * The stop no longer stands on the GPU: `offload` where the engine moves it to system memory
   * (grey, the rail's own colour), `over` where nothing does (red). The current stop keeps its
   * plain strength: where the launch stands is said by the value and the verdict, not by a mark.
   */
  readonly tone?: 'offload' | 'over';
  /**
   * The stop is in a zone the control marks apart (the memory past the length the model was trained
   * for): a divider stands on the track before the first stop of the zone, and its label is set in
   * italics. A second property of a stop, independent of `tone`: a stop can be both extended and over the card.
   */
  readonly zone?: 'extended';
}

export interface SliderAnchor {
  /** The stop the anchor sits under. */
  readonly index: number;
  /** The everyday word for that stop ("Book"). */
  readonly label: string;
}

interface SliderProps {
  /** The title in the header, also the accessible name of the thumb. */
  readonly label: string;
  /** The stops, in order. The slider snaps to them and shows one tick label each. */
  readonly stops: readonly SliderStop[];
  readonly index: number;
  readonly onIndexChange: (index: number) => void;
  /** The value in the header, right: the number in 13 / 600, the unit in `fg-2`. */
  readonly valueLabel: ReactNode;
  /** The info button next to the title. */
  readonly info?: ReactNode;
  /** One line that turns the value into a plain consequence. */
  readonly helper?: ReactNode;
  /** A raw argument overrides this control: it is disabled and says so. */
  readonly overriddenBy?: string;
  readonly disabled?: boolean;
  /** Everyday words under some of the stops, below the tick labels ("Chat", "Report", "Book"). */
  readonly anchors?: readonly SliderAnchor[];
  /** A small dot above one stop's tick label: where the value is now in use (not the value being chosen). Hidden from assistive technology; say it in the helper. */
  readonly markerIndex?: number;
  /**
   * The pointer or the keyboard has settled on a value: the last change of a drag, or one key press.
   * `by` says which: a key held down commits at every repeat, so a caller that asks something of the
   * value (a preview) waits for the rest of the keys and answers a drag at once.
   */
  readonly onCommit?: (index: number, by: 'pointer' | 'keyboard') => void;
  /** Draws the thumb as hovered or focused without the pointer (the specimen). */
  readonly force?: 'hover' | 'focus';
  /** Only the track and the thumb: no header, ticks or helper (a small slider inside a row). */
  readonly bare?: boolean;
  readonly className?: string;
}

/**
 * Where the divider of a zone stands: halfway between the last stop before the zone and its first.
 * `null` for a slider with no zone, or one that starts inside it (nothing to divide from). The
 * thumb's centre runs from 8 px to 8 px short of the other end, which is what the stops' own layout
 * (`px-2` under the track) matches.
 */
export function dividerAt(stops: readonly Pick<SliderStop, 'zone'>[]): number | null {
  const first = stops.findIndex((stop) => stop.zone === 'extended');
  return first <= 0 ? null : (first - 0.5) / (stops.length - 1);
}

const TICK_TONE: Readonly<Record<'quiet' | 'offload' | 'over', string>> = {
  quiet: 'text-fg-3',
  offload: 'text-mem-offload',
  over: 'text-mem-over',
};

/** PageUp and PageDown jump two stops (DESIGN.md "Slider"); Radix's own jump is ten. */
const PAGE_STEP = 2;

function pageJump(event: KeyboardEvent, index: number, last: number, move: (next: number) => void): void {
  if (event.key !== 'PageUp' && event.key !== 'PageDown') return;
  event.preventDefault();
  event.stopPropagation();
  const next = event.key === 'PageUp' ? index + PAGE_STEP : index - PAGE_STEP;
  move(Math.min(last, Math.max(0, next)));
}

/**
 * A slider with named stops and a tick label under each. Arrow keys step, PageUp and PageDown jump
 * two, Home and End go to the ends. Hover adds a 4 px wash to the thumb, focus an iris ring and halo.
 */
export function Slider({
  label,
  stops,
  index,
  onIndexChange,
  valueLabel,
  info,
  helper,
  overriddenBy,
  disabled = false,
  anchors,
  markerIndex,
  onCommit,
  force,
  bare = false,
  className,
}: SliderProps) {
  const titleId = useId();
  // Whether the change that is being committed came from a key: set as the key goes down, gone once its event is over.
  const keyed = useRef(false);
  const last = stops.length - 1;
  const off = disabled || overriddenBy !== undefined;
  const stop = stops[index];
  const divider = dividerAt(stops);
  return (
    <div className={className}>
      <div className={cn('mb-2.5 flex items-center gap-1.5', bare && 'sr-only')}>
        <h4 id={titleId} className="m-0 text-sm font-semibold">
          {label}
        </h4>
        {info}
        {overriddenBy === undefined ? null : <OverrideBadge>{overriddenBy}</OverrideBadge>}
        <span className="ml-auto text-fg-2 [&_b]:font-semibold [&_b]:text-fg [&_b]:tabular-nums">{valueLabel}</span>
      </div>
      <Primitive.Root
        min={0}
        max={last}
        step={1}
        value={[index]}
        disabled={off}
        onValueChange={([next]) => {
          if (next !== undefined) onIndexChange(next);
        }}
        onValueCommit={([next]) => {
          if (next !== undefined) onCommit?.(next, keyed.current ? 'keyboard' : 'pointer');
        }}
        onKeyDownCapture={(event) => {
          keyed.current = true;
          queueMicrotask(() => {
            keyed.current = false;
          });
          pageJump(event, index, last, onIndexChange);
        }}
        className={cn('relative flex h-5 touch-none items-center select-none', off && 'opacity-(--ib-disabled-opacity)')}
      >
        <Primitive.Track className="relative h-1 grow rounded-[2px] bg-line-strong">
          <Primitive.Range className="absolute h-full rounded-[2px] bg-iris" />
          {divider === null || bare ? null : (
            <span
              aria-hidden="true"
              data-slider-divider=""
              style={{ left: `calc(8px + (100% - 16px) * ${String(divider)})` }}
              className="pointer-events-none absolute top-1/2 h-3 w-px -translate-x-1/2 -translate-y-1/2 bg-fg-3"
            />
          )}
        </Primitive.Track>
        <Primitive.Thumb
          aria-labelledby={titleId}
          aria-valuetext={stop?.valueText}
          data-ib-force={force}
          className="block size-4 rounded-full bg-white shadow-thumb outline-none hover:shadow-[var(--ib-shadow-thumb),0_0_0_4px_var(--ib-hover)] focus-visible:shadow-[0_0_0_1px_var(--ib-iris),0_0_0_4px_var(--ib-iris-soft)] focus-visible:outline-none"
        />
      </Primitive.Root>
      <div aria-hidden="true" className={cn('mt-1 flex justify-between px-2', bare && 'hidden')}>
        {stops.map((entry, position) => (
          <span
            key={`${String(position)}-${entry.label}`}
            className={cn(
              'relative flex w-0 justify-center text-2xs leading-4 whitespace-nowrap tabular-nums',
              position === index ? 'font-medium text-fg' : TICK_TONE[entry.tone ?? 'quiet'],
              entry.zone === 'extended' && 'italic',
            )}
          >
            {position === markerIndex ? (
              <span className="absolute -top-2.5 left-1/2 size-[5px] -translate-x-1/2 rounded-full bg-fg-3" />
            ) : null}
            {entry.label}
          </span>
        ))}
      </div>
      {anchors === undefined || bare ? null : (
        <div aria-hidden="true" className="mt-1.5 flex justify-between px-2">
          {stops.map((entry, position) => (
            <span
              key={`${String(position)}-${entry.label}`}
              // The words under the first and last stop lean into the track: centred, a long one ("Bookshelf", "Bücherregal") would stand out of the card.
              className={cn('flex w-0 text-xs leading-4 whitespace-nowrap text-fg-2', position === last ? 'justify-end' : position === 0 ? 'justify-start' : 'justify-center')}
            >
              {anchors.find((anchor) => anchor.index === position)?.label}
            </span>
          ))}
        </div>
      )}
      {helper === undefined ? null : <p className="mt-1.5 mb-0 text-xs text-fg-3">{helper}</p>}
    </div>
  );
}
