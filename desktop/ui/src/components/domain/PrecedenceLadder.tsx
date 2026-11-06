import { Fragment } from 'react';

import { CHEVRON_SEPARATOR } from '../../lib/symbols';
import { cn } from '../../lib/cn';
import { Tag } from '../ui/Tag';

interface PrecedenceLadderProps {
  /** "Precedence": the word before the ladder. */
  readonly heading: string;
  /** Strongest first. */
  readonly steps: readonly string[];
  /** Reads the order: "Precedence, strongest first". */
  readonly label: string;
  readonly className?: string;
}

/** Which source wins: raw arguments over Expert over the preset over the engine default. */
export function PrecedenceLadder({ heading, steps, label, className }: PrecedenceLadderProps) {
  return (
    <div className={cn('flex flex-wrap items-center gap-1.5 text-xs text-fg-3', className)}>
      <span>{heading}</span>
      <ol aria-label={label} className="m-0 flex list-none flex-wrap items-center gap-1.5 p-0">
        {steps.map((step, index) => (
          <Fragment key={step}>
            {index === 0 ? null : (
              <li aria-hidden="true" className="list-none">
                {CHEVRON_SEPARATOR}
              </li>
            )}
            <li>
              <Tag className={index === 0 ? 'border-line-hover text-fg' : undefined}>{step}</Tag>
            </li>
          </Fragment>
        ))}
      </ol>
    </div>
  );
}
