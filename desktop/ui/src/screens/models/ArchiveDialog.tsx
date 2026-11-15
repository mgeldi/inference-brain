// "Archive…" on a card: the decision in one dialog. It lists the files the archive deletes with
// their sizes and the total, the files that stay and why — shared with the cards that use them (D1),
// outside the model folder, already gone — and the origin the card offers for "download again" (D3):
// the recorded `[models.source]`, a repository found in the card's note that the person confirms with
// a box, or none.
//
// The list is the window's **plan**, worked out of the snapshot the page already holds (the row's own
// file and the daemon's size of it, and the other live rows that name the same file): the product
// service has no dry run, so the dialog says so beside the list, and the words of a finished archive
// come from the job's result, not from this plan. A refusal is said inside the dialog, which stays
// open; the end of an archive is the screen's toast.
import { useState } from 'react';

import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { FieldMessage } from '../../components/ui/Field';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { originOf, planOf } from './archive';
import type { ModelItem } from './items';
import type { Outcome } from './jobs';
import { sourceToWrite, type ArchiveAsk } from './useArchiveModel';
import { useAppState } from '../../app/AppContext';
import { keepLines, planBody, planLines, planNothing, planSummary } from './words';

interface ArchiveDialogProps {
  readonly item: ModelItem;
  /** Every served row: the plan asks which of them names the same file (D1). */
  readonly rows: readonly ModelItem['row'][];
  /** The catalog's settings, for the model folder the plan is bounded to. */
  readonly settings: Readonly<Record<string, unknown>> | null;
  /** The product's own models folder, when the catalog names no `model_dir`. */
  readonly productDir: string;
  readonly onArchive: (ask: ArchiveAsk) => Promise<Outcome>;
  readonly onClose: () => void;
  readonly onCloseAutoFocus: (event: Event) => void;
}

function Lines({ items }: { readonly items: readonly string[] }) {
  return (
    <ul className="m-0 grid list-none gap-1 p-0">
      {items.map((line) => (
        <li key={line} className="min-w-0 truncate text-sm leading-[20px]" title={line}>
          {line}
        </li>
      ))}
    </ul>
  );
}

function Heading({ children }: { readonly children: string }) {
  return <h3 className="m-0 text-xs font-medium text-fg-3">{children}</h3>;
}

/** The origin section: what the card records, what its note names, or nothing at all. */
function Origin({ item }: { readonly item: ModelItem }) {
  const { t, tn } = useI18n();
  const origin = originOf(item);
  if (origin.kind === 'recorded') {
    return (
      <div className="grid gap-1">
        <span className="text-sm text-fg-2">
          {origin.source.revision === null
            ? t('models.archive.originRecorded', { repo: origin.source.repo })
            : t('models.archive.originRecordedRevision', { repo: origin.source.repo, revision: origin.source.revision })}
        </span>
        <span className="text-xs text-fg-3">{tn('models.archive.originFiles', origin.source.files.length)}</span>
      </div>
    );
  }
  if (origin.kind === 'proposed') return <p className="m-0 text-sm text-fg-2">{t('models.archive.originProposed', { repo: origin.repo })}</p>;
  return <p className="m-0 text-sm text-fg-2">{t('models.archive.originNone')}</p>;
}

export function ArchiveDialog({ item, rows, settings, productDir, onArchive, onClose, onCloseAutoFocus }: ArchiveDialogProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const named = typeof settings?.model_dir === 'string' && settings.model_dir.trim() !== '' ? settings.model_dir : productDir;
  // Every shard and the prepared folder, with their bytes, as the catalog summary lists them.
  const files = useAppState((state) => state.product?.catalog.models.find((model) => model.key === item.key)?.files);
  const plan = planOf(item, rows, named, files ?? []);
  const origin = originOf(item);
  const [confirmOrigin, setConfirmOrigin] = useState(origin.kind === 'proposed');
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const deleted = planLines(plan, i18n);
  const kept = keepLines(plan, i18n);
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent
        title={t('models.archive.title', { model: item.name })}
        // A plan that deletes nothing does not say the files are deleted.
        description={t(planBody(plan))}
        closeLabel={t('models.archive.close')}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogBody className="gap-3">
          <div className="grid gap-1.5">
            <Heading>{t('models.archive.deleteHeading')}</Heading>
            {deleted.length === 0 ? <p className="m-0 text-sm text-fg-2">{planNothing(plan, i18n)}</p> : <Lines items={deleted} />}
          </div>
          {kept.length === 0 ? null : (
            <div className="grid gap-1.5">
              <Heading>{t('models.archive.keepHeading')}</Heading>
              <Lines items={kept} />
            </div>
          )}
          <div className="grid gap-1.5">
            <Heading>{t('models.archive.originHeading')}</Heading>
            <Origin item={item} />
            {origin.kind === 'proposed' ? (
              <Checkbox
                checked={confirmOrigin}
                disabled={busy}
                onCheckedChange={(next) => {
                  setConfirmOrigin(next === true);
                }}
                label={<span className="text-sm">{t('models.archive.originCheck')}</span>}
              />
            ) : null}
          </div>
          <Note>{t('models.archive.estimate')}</Note>
          {refusal === null ? null : <FieldMessage tone="error">{refusal}</FieldMessage>}
        </DialogBody>
        <DialogFooter summary={planSummary(plan, i18n)}>
          <DialogClose asChild>
            <Button variant="ghost" disabled={busy}>
              {t('models.archive.cancel')}
            </Button>
          </DialogClose>
          <Button
            variant="danger"
            busy={busy}
            disabled={busy}
            onClick={() => {
              setBusy(true);
              setRefusal(null);
              void onArchive({ item, source: sourceToWrite(item, confirmOrigin) }).then((outcome) => {
                setBusy(false);
                if (outcome.ok) onClose();
                else setRefusal(outcome.words === '' ? t('models.archive.failedNone') : t('models.archive.failed', { reason: outcome.words }));
              });
            }}
          >
            {t('models.archive.confirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
