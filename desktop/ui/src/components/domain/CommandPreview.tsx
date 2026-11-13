import { Fragment } from 'react';

import { cn } from '../../lib/cn';
import { SPACE } from '../../lib/symbols';

/** A piece of the command line: the program, plain arguments, an argument an override set, one it replaced. */
export type CommandPart =
  | { readonly kind: 'program'; readonly text: string }
  | { readonly kind: 'plain'; readonly text: string }
  | { readonly kind: 'override'; readonly text: string }
  | { readonly kind: 'replaced'; readonly text: string };

interface CommandPreviewProps {
  readonly parts: readonly CommandPart[];
  /** The accessible name of the block ("Command line"). */
  readonly label: string;
  /** Spoken before an overriding argument and after a replaced one ("overrides"). */
  readonly overrideLabel: string;
  readonly replacedLabel: string;
  readonly className?: string;
}

/**
 * The command line the engine will get, in Geist Mono on a recessed field. An argument that an
 * override set is marked in `warn`; the one it replaced is struck through. Colour is not the only
 * cue: both carry a spoken label.
 */
export function CommandPreview({ parts, label, overrideLabel, replacedLabel, className }: CommandPreviewProps) {
  return (
    <div
      role="group"
      aria-label={label}
      className={cn(
        'rounded-lg border border-line bg-field px-3 py-2.5 font-mono text-code leading-[22px] [overflow-wrap:anywhere] text-fg-2',
        className,
      )}
    >
      {parts.map((part, index) => (
        // The parts are an ordered command line; the position is the identity.
        <Fragment key={index}>
          {index === 0 ? null : SPACE}
          {part.kind === 'program' ? <span className="text-fg">{part.text}</span> : null}
          {part.kind === 'plain' ? part.text : null}
          {part.kind === 'override' ? (
            <mark className="rounded-[3px] bg-warn-soft px-[3px] py-px text-warn-fg">
              <span className="sr-only">{overrideLabel} </span>
              {part.text}
            </mark>
          ) : null}
          {part.kind === 'replaced' ? (
            <s className="text-fg-3 decoration-fg-3">
              {part.text}
              <span className="sr-only"> {replacedLabel}</span>
            </s>
          ) : null}
        </Fragment>
      ))}
    </div>
  );
}
