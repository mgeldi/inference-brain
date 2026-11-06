// The diagnostics' "Archive all N": the bulk form of the archive (`ArchiveModels`), for the cards the
// strict check names whose file is already gone. The confirm says what the write does and, above all,
// what it does **not** do: no file is deleted here, because the files are gone — the cards stop being
// problems, and every knob, speed history and recipe of each stays. The list is the cards by name, so
// the person sees which N the button means before pressing it. A refusal is said inside the dialog,
// which stays open; the end of the write is the screen's toast.
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../../components/ui/Dialog';
import { Button } from '../../../components/ui/Button';
import { useI18n } from '../../../i18n/react';

interface BulkArchiveDialogProps {
  /** The names of the cards the write archives, in the order the report named them. */
  readonly names: readonly string[];
  readonly busy: boolean;
  readonly onConfirm: () => void;
  readonly onClose: () => void;
}

export function BulkArchiveDialog({ names, busy, onConfirm, onClose }: BulkArchiveDialogProps) {
  const { t } = useI18n();
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent
        title={t('settings.diagnostics.archiveAll.title', { count: names.length })}
        description={t('settings.diagnostics.archiveAll.body')}
        closeLabel={t('settings.diagnostics.archiveAll.close')}
      >
        <DialogBody className="gap-3">
          <ul
            aria-label={t('settings.diagnostics.archiveAll.listLabel')}
            className="m-0 grid max-w-[72ch] list-disc gap-1 pl-5 text-sm leading-[20px]"
          >
            {names.map((name) => (
              <li key={name} className="min-w-0 break-words">
                {name}
              </li>
            ))}
          </ul>
        </DialogBody>
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost" disabled={busy}>
              {t('settings.diagnostics.archiveAll.cancel')}
            </Button>
          </DialogClose>
          <Button
            variant="danger"
            busy={busy}
            disabled={busy}
            onClick={() => {
              onConfirm();
            }}
          >
            {t('settings.diagnostics.archiveAll.confirm', { count: names.length })}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
