import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

export interface Counter {
  readonly label: string;
  /** The measured number, formatted. */
  readonly value: ReactNode;
  /** The unit, small and quiet, after the number. */
  readonly unit?: string;
}

interface CounterRowProps {
  readonly counters: readonly Counter[];
  readonly className?: string;
}

/** Live numbers the gateway counted: a label over a 16 / 500 tabular value. Never a stat tile. */
export function CounterRow({ counters, className }: CounterRowProps) {
  return (
    <dl className={cn('m-0 flex flex-wrap gap-7', className)}>
      {counters.map((counter) => (
        <div key={counter.label} className="grid">
          <dt className="text-xs leading-[18px] whitespace-nowrap text-fg-3">{counter.label}</dt>
          <dd className="m-0 text-lg leading-6 font-medium whitespace-nowrap tabular-nums">
            {counter.value}
            {counter.unit === undefined ? null : <small className="ml-1 text-xs font-normal text-fg-3">{counter.unit}</small>}
          </dd>
        </div>
      ))}
    </dl>
  );
}
