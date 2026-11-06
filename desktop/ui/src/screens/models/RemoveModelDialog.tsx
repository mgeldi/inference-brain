// Taking a model out of the list. The entry goes; the file stays on this PC unless the person ticks the
// box, which is off at first and only there when the row has a file the product service can delete. A
// refusal (or a job that fails) is said inside the dialog, which stays open; the end of a removal is the
// screen's toast.
import { useState } from 'react';

import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { FieldMessage } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import type { Outcome } from './jobs';
import type { ModelItem } from './items';
import { deletableFile } from './remove';
import { bytesText } from './words';

interface RemoveModelDialogProps {
  readonly item: ModelItem;
  readonly onRemove: (item: ModelItem, deleteFile: boolean) => Promise<Outcome>;
  readonly onClose: () => void;
  readonly onCloseAutoFocus: (event: Event) => void;
}

export function RemoveModelDialog({ item, onRemove, onClose, onCloseAutoFocus }: RemoveModelDialogProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const file = deletableFile(item);
  const [deleteFile, setDeleteFile] = useState(false);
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
        title={t('models.remove.title', { model: item.name })}
        description={t('models.remove.body')}
        closeLabel={t('models.remove.close')}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogBody>
          {file === null ? null : (
            <Checkbox
              checked={deleteFile}
              disabled={busy}
              onCheckedChange={(next) => {
                setDeleteFile(next === true);
              }}
              label={
                file.bytes === null
                  ? t('models.remove.deleteFileUnknown')
                  : t('models.remove.deleteFile', { size: bytesText(file.bytes, i18n) })
              }
            />
          )}
          {refusal === null ? null : <FieldMessage tone="error">{refusal}</FieldMessage>}
        </DialogBody>
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost" disabled={busy}>
              {t('models.remove.cancel')}
            </Button>
          </DialogClose>
          <Button
            variant="danger"
            busy={busy}
            disabled={busy}
            onClick={() => {
              setBusy(true);
              setRefusal(null);
              void onRemove(item, deleteFile && file !== null).then((outcome) => {
                setBusy(false);
                if (outcome.ok) onClose();
                else setRefusal(outcome.words === '' ? t('models.remove.failedNone') : t('models.remove.failed', { reason: outcome.words }));
              });
            }}
          >
            {t('models.remove.confirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
