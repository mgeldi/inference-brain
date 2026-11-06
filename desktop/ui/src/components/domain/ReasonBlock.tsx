import { Info } from 'lucide-react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from '../ui/Icon';

interface ReasonBlockProps {
  /** The headline: "This engine reports no speed". */
  readonly title: string;
  readonly children: ReactNode;
  readonly className?: string;
}

/** Why a number is missing: `info`, a 500 headline and a sentence in `fg-2` (max 72ch). Never a bare "no data". */
export function ReasonBlock({ title, children, className }: ReasonBlockProps) {
  return (
    <div className={cn('grid grid-cols-[16px_minmax(0,1fr)] items-start gap-x-2.5 gap-y-1', className)}>
      <Icon icon={Info} className="mt-0.5 text-fg-3" />
      <b className="font-medium">{title}</b>
      <p className="col-start-2 m-0 max-w-[72ch] text-xs leading-[18px] text-fg-2">{children}</p>
    </div>
  );
}

interface WhyProps {
  readonly id?: string;
  readonly lead?: ReactNode;
  readonly children: ReactNode;
  readonly className?: string;
}

/** The reason under a control that is off (`.why`): `info` 14, 12 / 18 `fg-3`, an optional 500 lead. */
export function Why({ id, lead, children, className }: WhyProps) {
  return (
    <p id={id} className={cn('m-0 flex items-start gap-1.5 text-xs leading-[18px] text-fg-3', className)}>
      <Icon icon={Info} size={14} className="mt-0.5" />
      <span>
        {lead === undefined ? null : <b className="font-medium text-fg-2">{lead} </b>}
        {children}
      </span>
    </p>
  );
}
