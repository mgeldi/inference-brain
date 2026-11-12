// The question before a cancel that deletes something: while the model downloads, "Cancel setup" throws away
// the part of the file that has come (the download's own cleanup), so it asks first. The engine stays.
import { Button } from '../../components/ui/Button';
import { Dialog, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { useI18n } from '../../i18n/react';

interface CancelSetupDialogProps {
  /** The size of the part downloaded so far, worded: the most a cancel deletes. */
  readonly size: string;
  /** The files are being checked: what lay here stays, so no size is named. */
  readonly checking: boolean;
  readonly onKeep: () => void;
  readonly onCancel: () => void;
}

export function CancelSetupDialog({ size, checking, onKeep, onCancel }: CancelSetupDialogProps) {
  const { t } = useI18n();
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onKeep();
      }}
    >
      <DialogContent title={t('wizard.recommend.confirm.title')} description={checking ? t('wizard.recommend.confirm.bodyChecking') : t('wizard.recommend.confirm.body', { size })}>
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
