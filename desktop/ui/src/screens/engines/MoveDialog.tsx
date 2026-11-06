// Moving the models of one build onto the build whose card was asked (EN5). The confirm names how many
// models go and where, says that each keeps its settings and that a running model changes at its next
// start (nothing is stopped), and says what does not travel: a model's speed history and saved
// conversations stay with the engine it ran on. A row the service keeps where it is is listed with the
// reason and the dialog stays open; a move that went through closes it, and the toast has said so.
import { useState } from 'react';

import { Button } from '../../components/ui/Button';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { FieldMessage } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import type { Outcome } from './jobs';
import { KeptList } from './KeptList';
import type { Build } from './model';
import { keptLines, moveNames, moveReport, stayLead, stayTone, type KeptLine } from './moveModels';

interface MoveDialogProps {
  /** The build the models leave. */
  readonly from: Build;
  /** The build whose card was asked: the models come here. */
  readonly to: Build;
  readonly family: string;
  /** What the window knows of the rows of the catalog, by key: the names a person meets on the Models screen. */
  readonly modelNames: ReadonlyMap<string, string>;
  readonly onMove: (from: Build, to: Build, target: string) => Promise<Outcome>;
  readonly onClose: () => void;
  readonly onCloseAutoFocus: (event: Event) => void;
}

/** What the move left behind: the rows that stay, and the sentence above them. */
interface Stay {
  readonly lead: string;
  readonly tone: 'warn' | 'error';
  readonly lines: readonly KeptLine[];
}

export function MoveDialog({ from, to, family, modelNames, onMove, onClose, onCloseAutoFocus }: MoveDialogProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const { source, target } = moveNames(from, to, family, i18n);
  const [busy, setBusy] = useState(false);
  const [stay, setStay] = useState<Stay | null>(null);
  /** The words of a move that did not go: nothing to move, or what the service said. */
  const [failure, setFailure] = useState<string | null>(null);
  const finished = stay !== null || failure !== null;

  const move = (): void => {
    setBusy(true);
    void onMove(from, to, target).then((outcome) => {
      setBusy(false);
      const report = moveReport(outcome);
      if (report.kind === 'moved' && report.kept.length === 0) onClose();
      else if (report.kind === 'moved') setStay({ lead: stayLead(i18n, report.moved.length, target), tone: stayTone(report.moved.length), lines: keptLines(report.kept, i18n, modelNames) });
      else if (report.kind === 'stayed') setStay({ lead: stayLead(i18n, 0, target), tone: stayTone(0), lines: keptLines(report.kept, i18n, modelNames) });
      else setFailure(report.kind === 'nothing' ? t('engines.move.nothing', { source }) : report.words);
    });
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent
        title={i18n.tn('engines.move.title', from.models, { source, target })}
        description={t('engines.move.body', { target })}
        closeLabel={t('engines.plan.close')}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogBody>
          <span className="text-xs leading-4 text-fg-3">{t('engines.move.history', { target })}</span>
          {stay === null ? null : <KeptList lead={stay.lead} tone={stay.tone} lines={stay.lines} />}
          {failure === null ? null : <FieldMessage tone="error">{failure}</FieldMessage>}
        </DialogBody>
        <DialogFooter className="flex-wrap">
          <DialogClose asChild>
            <Button variant="ghost">{t(finished ? 'engines.plan.close' : 'engines.move.cancel')}</Button>
          </DialogClose>
          {finished ? null : (
            <Button variant="primary" busy={busy} disabled={busy} onClick={move}>
              {t('engines.move.confirm')}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
