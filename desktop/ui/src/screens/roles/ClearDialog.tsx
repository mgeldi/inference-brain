// Clearing a role: it asks first, because apps that send the name are answered "unknown model" from
// then on. The words of a refusal (a role of the shared catalog is not the user's to clear) stay in
// the dialog until the person closes it.
import { useState } from 'react';

import { Button } from '../../components/ui/Button';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { FieldMessage } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import type { WriteOutcome } from './useRoleActions';

interface ClearDialogProps {
  readonly name: string;
  readonly onClear: (name: string) => Promise<WriteOutcome>;
  readonly onClose: () => void;
  readonly onCloseAutoFocus: (event: Event) => void;
}

export function ClearDialog({ name, onClear, onClose, onCloseAutoFocus }: ClearDialogProps) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent
        title={t('roles.clear.title', { name })}
        description={t('roles.clear.body', { name })}
        closeLabel={t('roles.clear.close')}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        {refusal === null ? (
          <div className="h-5" aria-hidden="true" />
        ) : (
          <DialogBody>
            <FieldMessage tone="error">
              {t('roles.clear.failed')} {refusal}
            </FieldMessage>
          </DialogBody>
        )}
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost">{t('roles.clear.cancel')}</Button>
          </DialogClose>
          <Button
            variant="danger"
            busy={busy}
            disabled={busy}
            onClick={() => {
              setBusy(true);
              void onClear(name).then((outcome) => {
                setBusy(false);
                if (outcome.ok) onClose();
                else setRefusal(outcome.words ?? '');
              });
            }}
          >
            {t('roles.clear.confirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
