import { cn } from '../../lib/cn';
import { StateGlyph } from '../state/StateGlyph';
import type { GlyphName } from '../state/glyphs';

interface LiveModelCardProps {
  readonly state: GlyphName;
  /** The model's name, or what stands in for it. */
  readonly name: string;
  /** The state's name and its facts, one line. */
  readonly detail: string;
  /** Hovering a parent with the `group` class moves the border one step. */
  readonly className?: string;
}

/**
 * The live-model card at the foot of the sidebar: state glyph and model name over the state and
 * its facts. Below 960 px the sidebar is a rail and the card is its glyph alone; the words stay
 * for assistive technology.
 */
export function LiveModelCard({ state, name, detail, className }: LiveModelCardProps) {
  return (
    <div
      className={cn(
        'rounded-lg border border-line bg-surface px-3 py-2.5 shadow-hi transition-colors duration-(--ib-duration-fast) group-hover:border-line-strong',
        'max-[959px]:grid max-[959px]:size-10 max-[959px]:place-items-center max-[959px]:border-transparent max-[959px]:bg-transparent max-[959px]:p-0 max-[959px]:shadow-none',
        className,
      )}
    >
      <div className="flex min-w-0 items-center gap-2 font-medium">
        <StateGlyph name={state} />
        <span className="truncate max-[959px]:sr-only">{name}</span>
      </div>
      <div className="mt-0.5 ml-6 truncate text-xs leading-[18px] text-fg-3 max-[959px]:sr-only">{detail}</div>
    </div>
  );
}
