// Taking a build out of the list. A build Inference Brain installed can lose its files with it (the
// box is on); an adopted one never does: only the entry goes, and the dialog says so. An engine of the
// owner's own configuration (F13) is the same, in stronger words: its files are never touched, and the
// product service — which sees the whole configuration, the user catalog and the machine overlay, not
// only what the window lists — is what refuses an engine models run on. That refusal lands here with
// the names of the rows and the next step (`removalWords.ts`); the menu leaves the button free for it.
// A refusal the service states with a code is its verdict on a fact — models run on this engine, the
// entry sits in a file this app does not edit — so the confirm button goes away with it: asking again
// asks for the same sentence. A failure the window has no code for may be a passing one, so its button
// stays, and Cancel stays whatever the refusal.
//
// EN5: when the refusal is "models run on it" and another build of the same engine is registered, the
// dialog offers to move all of them there and then remove (`moveModels.ts`): one primary button in the
// place of the confirm that would only be refused again. A row the service keeps where it is stops the
// removal: the dialog lists those rows with the reason and stays open.
import { useState } from 'react';

import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { FieldMessage } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import type { Outcome } from './jobs';
import type { Build } from './model';
import { KeptList } from './KeptList';
import { keptLines, moveNames, moveThenRemove, stayLead, stayTone, type KeptLine } from './moveModels';
import { inUseTotal, removalRefusal } from './removalWords';
import { buildName, engineTitle } from './words';

interface RemoveDialogProps {
  readonly build: Build;
  readonly family: string;
  /** What the window knows of the rows of the catalog, by key: the names a person meets on the Models screen. */
  readonly modelNames: ReadonlyMap<string, string>;
  readonly onRemove: (build: Build, deleteFiles: boolean, engine: string) => Promise<Outcome>;
  /** The build the models would move to, when another build of the same kind works; `null` offers no move. */
  readonly moveTo: Build | null;
  /** Moves the models of the build onto `to` (named `target` in the toast) and answers how the job ended. */
  readonly onMove: (to: Build, target: string) => Promise<Outcome>;
  readonly onClose: () => void;
  readonly onCloseAutoFocus: (event: Event) => void;
}

/** What a refusal said, and whether the product stated it with a code of its own (which will not change). */
interface Refusal {
  readonly words: string;
  readonly hint: string | null;
  readonly standing: boolean;
  /** How many models run on the build, when the refusal says so and they can move: the dialog offers the move. */
  readonly movable: number | null;
}

/** What a move left behind: the sentence and the rows that stay. The build is still there. */
interface Stay {
  readonly lead: string;
  readonly tone: 'warn' | 'error';
  readonly lines: readonly KeptLine[];
}

export function RemoveDialog({ build, family, modelNames, onRemove, moveTo, onMove, onClose, onCloseAutoFocus }: RemoveDialogProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const managed = build.runtime.ownership === 'managed';
  const configured = build.runtime.ownership === 'configured';
  const [deleteFiles, setDeleteFiles] = useState(managed);
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [stay, setStay] = useState<Stay | null>(null);
  const own = buildName(build.runtime, family, i18n);
  const name = engineTitle(build.runtime, family, i18n);
  const target = moveTo === null ? null : moveNames(build, moveTo, family, i18n).target;
  const standing = refusal?.standing === true;
  /** The move on offer: models run on the build, and another build of its kind can take them. */
  const movable = refusal?.movable ?? null;
  const offer = movable !== null && moveTo !== null && target !== null ? { to: moveTo, target, count: movable } : null;

  /** What a failed removal says: the words for the code the service gave, else its own; with the move on offer where models can go. */
  const refuse = (outcome: Outcome): void => {
    const said = removalRefusal(outcome.job, i18n, modelNames);
    const count = moveTo === null ? null : inUseTotal(outcome.job);
    const hint = said === null ? null : count !== null && target !== null ? t('engines.remove.moveHint', { target }) : said.hint;
    setRefusal({ words: said === null ? outcome.words : said.words, hint, standing: said !== null, movable: count });
  };

  const remove = (): void => {
    setBusy(true);
    void onRemove(build, managed && deleteFiles, own).then((outcome) => {
      setBusy(false);
      if (outcome.ok) onClose();
      else refuse(outcome);
    });
  };

  const moveAndRemove = (to: Build, targetName: string): void => {
    setBusy(true);
    void moveThenRemove(
      () => onMove(to, targetName),
      () => onRemove(build, managed && deleteFiles, own),
    ).then((end) => {
      setBusy(false);
      if (end.kind === 'removed') onClose();
      else if (end.kind === 'stay') {
        setRefusal(null);
        setStay({ lead: stayLead(i18n, end.moved, targetName), tone: stayTone(end.moved), lines: keptLines(end.kept, i18n, modelNames) });
      } else if (end.kind === 'move-failed') setRefusal({ words: end.words, hint: null, standing: false, movable: refusal?.movable ?? null });
      else refuse(end.outcome);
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
        title={configured ? t('engines.remove.titleConfigured', { name }) : t('engines.remove.title', { name, version: build.runtime.version })}
        description={configured ? t('engines.remove.bodyConfigured') : managed ? t('engines.remove.bodyManaged') : t('engines.remove.bodyAdopted')}
        closeLabel={t('engines.plan.close')}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        {/* No box and no refusal: no body, so the footer sits under the description without a gap. */}
        {!managed && refusal === null && stay === null ? null : (
          <DialogBody>
            {managed ? (
              <div className="grid gap-1">
                <Checkbox checked={deleteFiles} onCheckedChange={(next) => { setDeleteFiles(next === true); }} label={t('engines.remove.deleteFiles')} />
                <span className="pl-6 text-xs text-fg-3">{t('engines.remove.deleteFilesHint')}</span>
              </div>
            ) : null}
            {refusal === null ? null : (
              <div className="grid gap-1">
                <FieldMessage tone="error">{refusal.words}</FieldMessage>
                {refusal.hint === null ? null : <span className="text-xs leading-4 text-fg-3">{refusal.hint}</span>}
              </div>
            )}
            {stay === null ? null : <KeptList lead={stay.lead} tone={stay.tone} lines={stay.lines} note={t('engines.remove.kept')} />}
          </DialogBody>
        )}
        <DialogFooter className="flex-wrap">
          <DialogClose asChild>
            <Button variant="ghost">{t(stay === null ? 'engines.remove.cancel' : 'engines.plan.close')}</Button>
          </DialogClose>
          {stay !== null ? null : offer !== null ? (
            <Button
              variant="primary"
              busy={busy}
              disabled={busy}
              onClick={() => {
                moveAndRemove(offer.to, offer.target);
              }}
            >
              {t('engines.remove.move', { count: offer.count, target: offer.target })}
            </Button>
          ) : (
            <Button variant="danger" busy={busy} disabled={busy || standing} onClick={remove}>
              {t('engines.remove.confirm')}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
