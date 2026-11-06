// The confirmation before the GPU is taken back: the lender loses the card at once, so this is a
// protected decision (a modal dialog), not a click that happens. Cancel is where focus starts.
import { TriangleAlert } from 'lucide-react';
import type { RefObject } from 'react';

import { Button } from '../../components/ui/Button';
import { Dialog, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';

interface TakeBackDialogProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** Who has the GPU; one name asks about that app, several ask about every app. */
  readonly holders: readonly string[];
  readonly onConfirm: () => void;
  /** The button that opened the dialog: focus returns to it, as there is no trigger for Radix to return to. */
  readonly opener: RefObject<HTMLElement | null>;
}

/** The dialog. */
export function TakeBackDialog({ open, onOpenChange, holders, onConfirm, opener }: TakeBackDialogProps) {
  const { t } = useI18n();
  const [only] = holders;
  const title = holders.length === 1 && only !== undefined ? t('home.lease.confirmTitle', { holder: only }) : t('home.lease.confirmTitleMany');
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        title={title}
        description={t('home.lease.confirmBody')}
        icon={<Icon icon={TriangleAlert} size={20} className="text-warn" />}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          opener.current?.focus();
        }}
      >
        <div aria-hidden="true" className="h-4" />
        <DialogFooter className="justify-end">
          <Button
            variant="ghost"
            onClick={() => {
              onOpenChange(false);
            }}
          >
            {t('home.lease.confirmCancel')}
          </Button>
          <Button
            variant="danger"
            onClick={() => {
              onOpenChange(false);
              onConfirm();
            }}
          >
            {t('home.lease.confirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
