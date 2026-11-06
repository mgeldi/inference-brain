import type { LucideIcon } from 'lucide-react';

import { Button, type ButtonSize, type ButtonVariant } from '../../components/ui/Button';
import { Tooltip } from '../../components/ui/Tooltip';

interface ReasonButtonProps {
  readonly variant?: ButtonVariant;
  readonly size?: ButtonSize;
  readonly icon?: LucideIcon;
  readonly label: string;
  /** Why it cannot be done; the button stays where it is, dimmed, and says so on hover and focus. */
  readonly reason: string;
}

/**
 * An action that has nothing behind it yet. It is drawn, dimmed, and stays in the tab order so that
 * the reason reaches a keyboard and a screen reader (`aria-disabled`, not `disabled`); pressing it
 * does nothing.
 */
export function ReasonButton({ variant = 'ghost', size = 'sm', icon, label, reason }: ReasonButtonProps) {
  return (
    <Tooltip content={reason}>
      <Button
        variant={variant}
        size={size}
        icon={icon}
        aria-disabled="true"
        aria-description={reason}
        className="opacity-(--ib-disabled-opacity)"
        onClick={(event) => {
          event.preventDefault();
        }}
      >
        {label}
      </Button>
    </Tooltip>
  );
}
