// The question before a cancel that deletes something: while the model downloads, "Cancel setup" throws away
// the part of the file that has come (the download's own cleanup), so it asks first. The engine stays.
import { Button } from '../../components/ui/Button';
import { Dialog, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { useI18n } from '../../i18n/react';

interface CancelSetupDialogProps {
  /** The size of the part downloaded so far, worded. */
  readonly size: string;
  readonly onKeep: () => void;
  readonly onCancel: () => void;
}

export function CancelSetupDialog({ size, onKeep, onCancel }: CancelSetupDialogProps) {
  const { t } = useI18n();
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onKeep();
      }}
    >
      <DialogContent title={t('wizard.recommend.confirm.title')} description={t('wizard.recommend.confirm.body', { size })}>
        <div className="h-5" aria-hidden="true" />
        <DialogFooter>
          <Button variant="secondary" onClick={onKeep}>
            {t('wizard.recommend.confirm.keep')}
          </Button>
          <Button variant="danger" onClick={onCancel}>
            {t('wizard.recommend.cancel')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
