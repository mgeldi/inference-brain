// The head of the model page: its name, one line of state with three facts, and the two things the
// state offers here — the start of this model (the same start the start page and the Models list
// use, through the memory check, wired by `ModelDetail.tsx`) and the unloading of what runs. Which
// word the start says and whether it can be pressed is `headStart.ts`; `HeadActions` draws that.
// The head's "more" menu is the archive's door: "Archive…" for a card that has its model, and the
// two ways back ("Download again", "Choose file…") for a card whose data is gone.
import { shownQuant } from '../../lib/quant';
import { Ellipsis, Power } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import { useState } from 'react';
import type { ReactNode } from 'react';

import { useAppState, useStore } from '../../app/AppContext';
import { borrowerHoldsGpu, liveStateOf } from '../../app/liveState';
import { StateLine } from '../../components/state/StateLine';
import { Note } from '../../components/ui/Note';
import { Button, IconButton } from '../../components/ui/Button';
import { MENU_ITEM, MENU_PANEL } from '../../components/ui/menuStyles';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { BLOCK_LABEL, type ArchiveGate } from '../models/archive';
import { useRunAction } from '../models/jobs';
import { rowEngineName } from '../engines/words';
import { archivedWords } from '../models/words';
import { faultOfKey, faultSentence, faultWaysForKey } from '../models/fault';
import { FaultActions } from '../models/RowActionView';
import { headStartOf } from './headStart';
import type { HeadStart } from './headStart';
import type { ModelDetail } from './useModelDetail';
import { draftLayersNote, kText } from './words';
import { UpgradeButton } from '../recipes/UpgradeAction';

/** The kinds of live state that belong to the model the card is about (the others are about the service). */
const OF_THE_MODEL = new Set(['ready', 'loading', 'restoring', 'sleeping', 'lent', 'failed']);

/** The live states in which a model stands in the way of another one starting (the Models list's own rule). */
const RUNNING = new Set(['ready', 'loading', 'restoring', 'sleeping']);

/** What the page brings to the head's start: where the page stands, and the two things the button does. */
export interface StartWiring {
  /** A start, a switch, or the save that comes first, has been sent and has not ended. */
  readonly pending: boolean;
  /** The bar would save if it were asked. */
  readonly canApply: boolean;
  /** The start of the model that does not run (the Models list's load, refusal in a toast). */
  readonly startNow: () => void;
  /** The bar's save first, then the start; the bar's arguments question included. */
  readonly saveAndStart: () => void;
}

interface HeadActionsProps {
  readonly start: HeadStart;
  /** This model runs, so the head offers unloading it. */
  readonly running: boolean;
  /** A start, a switch, or the save that comes first, has been sent and has not ended. */
  readonly pending: boolean;
  /** The unload has been sent and has not ended. */
  readonly unloadBusy: boolean;
  readonly onUnload: () => void;
  readonly onStart: () => void;
  readonly onSaveAndStart: () => void;
  /** The archive's door, when the page wires one. */
  readonly archive?: HeadArchive;
  /** The model's name, for the menu's accessible label. */
  readonly model?: string;
  /** The row's catalog key: where the focus goes back to from a dialog the menu opened. */
  readonly rowKey?: string;
}

/**
 * The head's buttons. A start in flight holds every one of them, as the start page's head does, and a
 * model that runs has no start to offer — its state line says it runs.
 */
export function HeadActions({ start, running, pending, unloadBusy, onUnload, onStart, onSaveAndStart, archive, model = '', rowKey = '' }: HeadActionsProps): ReactNode {
  const { t, dynamic } = useI18n();
  const flight = start.kind === 'busy' || pending;
  if (start.kind === 'none' && !running && archive === undefined) return null;
  const save = start.kind === 'save-and-start';
  return (
    <div className="ml-auto flex flex-none items-center gap-1.5">
      {start.kind === 'none' ? null : (
        <Button
          variant={start.variant}
          busy={start.kind === 'busy'}
          disabled={flight || !start.enabled}
          onClick={flight ? undefined : save ? onSaveAndStart : onStart}
        >
          {dynamic(start.label)}
        </Button>
      )}
      {running ? (
        <Button
          variant="ghost"
          icon={Power}
          busy={unloadBusy}
          disabled={unloadBusy || flight}
          onClick={unloadBusy || flight ? undefined : onUnload}
        >
          {t('modelDetail.head.unload')}
        </Button>
      ) : null}
      {archive === undefined ? null : <HeadArchiveMenu archive={archive} model={model} rowKey={rowKey === '' ? model : rowKey} />}
    </div>
  );
}

function useUnload(detail: ModelDetail): { readonly busy: boolean; readonly run: () => void } {
  const run = useRunAction();
  const store = useStore();
  const [busy, setBusy] = useState(false);
  return {
    busy,
    run: () => {
      setBusy(true);
      void run({ action: 'control', command: { action: 'unload' } }).then((outcome) => {
        setBusy(false);
        if (outcome.ok) return;
        store.dispatch({
          kind: 'toast',
          toast: {
            kind: 'bad',
            title: 'modelDetail.head.unloadRefused',
            description: outcome.words === '' ? 'modelDetail.head.unloadNone' : 'models.refused.reason',
            values: { model: detail.name, reason: outcome.words },
            // The stop was refused and nothing changed: the toast passes.
            passes: true,
          },
        });
      });
    },
  };
}

/** The archive's door on the model page: the entries the row's state offers, and their reasons. */
export interface HeadArchive {
  readonly archived: boolean;
  /** The card records an origin, so "Download again" has something to ask. */
  readonly hasSource: boolean;
  readonly gate: ArchiveGate;
  readonly onArchive: () => void;
  readonly onDownloadAgain: () => void;
  readonly onChooseFile: () => void;
}

/** The head's "more" menu: "Archive…" for a card that has its model, the ways back for a card that lost it. */
function HeadArchiveMenu({ archive, model, rowKey }: { readonly archive: HeadArchive; readonly model: string; readonly rowKey: string }): ReactNode {
  const { t } = useI18n();
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <IconButton icon={Ellipsis} label={t('models.menu.more', { model })} dense tip={false} data-model-menu={rowKey} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={4}
          collisionPadding={8}
          className={cn(MENU_PANEL, 'z-(--ib-z-popover) min-w-[200px] data-[state=open]:animate-enter')}
        >
          {archive.archived ? (
            <>
              {archive.hasSource ? (
                <DropdownMenu.Item
                  onSelect={() => {
                    archive.onDownloadAgain();
                  }}
                  className={MENU_ITEM}
                >
                  {t('models.archived.download')}
                </DropdownMenu.Item>
              ) : null}
              <DropdownMenu.Item
                onSelect={() => {
                  archive.onChooseFile();
                }}
                className={MENU_ITEM}
              >
                {t('models.archived.choose')}
              </DropdownMenu.Item>
            </>
          ) : archive.gate.can ? (
            <DropdownMenu.Item
              onSelect={() => {
                archive.onArchive();
              }}
              className={MENU_ITEM}
            >
              {t('models.archive.action')}
            </DropdownMenu.Item>
          ) : (
            <DropdownMenu.Item disabled className={cn(MENU_ITEM, 'h-auto items-start py-1.5 data-[disabled]:opacity-100')}>
              <span className="grid gap-0.5">
                <span className="opacity-(--ib-disabled-opacity)">{t('models.archive.action')}</span>
                <span className="max-w-[260px] text-xs leading-4 text-fg-3">{t(BLOCK_LABEL[archive.gate.block])}</span>
              </span>
            </DropdownMenu.Item>
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

export function DetailHead({
  detail,
  start: page,
  archive,
  model,
}: {
  readonly detail: ModelDetail;
  readonly start: StartWiring;
  readonly archive?: HeadArchive;
  /** The model's name, for the menu's accessible label. */
  readonly model?: string;
  /** The row's catalog key: where the focus goes back to from a dialog the menu opened. */
  readonly rowKey?: string;
}): ReactNode {
  const i18n = useI18n();
  const { t, format, dynamic } = i18n;
  const dashboard = useAppState((state) => state.dashboard);
  const product = useAppState((state) => state.product);
  const connection = useAppState((state) => state.connection);
  const unload = useUnload(detail);
  const live = liveStateOf({ connection, dashboard, product });
  // While a borrower holds the card and none of the daemon's models is loaded, `live.model` is only
  // the model last requested: this page's model is then "not loaded" like any other.
  const mine = !borrowerHoldsGpu(live) && live.model?.key === detail.row.key && OF_THE_MODEL.has(live.kind);
  const archived = detail.row.availability === 'archived';
  // The saved row could not be read for its launch (the preview refused it, nothing staged): the start
  // would be refused the same way, so the head offers none and says why, beside the check's own words.
  const unstartable = !archived && !detail.launchDirty && detail.baseline === null && detail.error !== null && !detail.pending;
  const start = headStartOf({
    thisRuns: detail.running,
    otherRuns: live.model !== null && live.model.key !== detail.row.key && RUNNING.has(live.kind),
    dirty: detail.dirty,
    pending: page.pending,
    canApply: page.canApply,
    archived,
    unusableFile:
      unstartable ||
      detail.row.availability === 'missing' ||
      (product?.catalog.models.find((candidate) => candidate.key === detail.row.key)?.file_fault ?? null) !== null,
  });
  const { row, upgrade } = detail;
  // A row that cannot start as it is set up says why on its page too, with the card's ways out.
  const fault = archived ? null : faultOfKey(product, row.key);
  const draftNote = draftLayersNote(i18n, detail.running, detail.draftLayers, upgrade);
  const engine = rowEngineName(i18n, row);
  const size = row.artifact_bytes === null ? null : format.bytes(row.artifact_bytes);
  const facts = [
    ...(detail.runningContext === null ? [] : [t('modelDetail.head.withMemory', { context: kText(i18n, detail.runningContext) })]),
    engine,
    [shownQuant(row), size].filter((part): part is string => part !== null && part !== '').join(`${SPACE}${MIDDLE_DOT}${SPACE}`),
  ].filter((fact) => fact !== '');
  return (
    <div className="mb-6 flex items-start gap-4 max-[699px]:flex-wrap" data-archived={archived ? '' : undefined}>
      <div className="min-w-0 flex-1">
        <h1 className={cn('m-0 text-xl font-semibold [overflow-wrap:anywhere]', archived && 'text-fg-2')}>{detail.name}</h1>
        <StateLine
          className="mt-1"
          state={mine ? live.glyph : 'stopped'}
          label={archived ? archivedWords(row, i18n) : mine ? dynamic(live.label) : t('modelDetail.head.notLoaded')}
          facts={archived ? facts.slice(1) : facts}
        />
        {upgrade === null ? null : (
          <div className={cn('mt-2', draftNote !== null && 'grid max-w-[72ch] justify-items-start gap-2')} data-draft-layers={draftNote === null ? undefined : ''}>
            {draftNote === null ? null : <Note tone="warn">{draftNote}</Note>}
            <UpgradeButton upgrade={upgrade} />
          </div>
        )}
        {fault !== null ? (
          <div className="mt-2 grid max-w-[72ch] justify-items-start gap-2" data-fault="">
            <Note tone="warn">{faultSentence(fault, engine, i18n, faultWaysForKey(fault, product, row.key, false))}</Note>
            <FaultActions modelKey={row.key} name={detail.name} fault={fault} />
          </div>
        ) : unstartable ? (
          <div className="mt-2 max-w-[72ch]" data-unstartable="">
            <Note tone="warn" lead={t('modelDetail.head.unstartable')}>
              {t('modelDetail.head.unstartableHelp', { engine })}
            </Note>
          </div>
        ) : null}
      </div>
      <HeadActions
        start={start}
        running={detail.running}
        pending={page.pending}
        unloadBusy={unload.busy}
        onUnload={unload.run}
        onStart={page.startNow}
        onSaveAndStart={page.saveAndStart}
        archive={archive}
        model={model ?? detail.name}
        rowKey={detail.row.key}
      />
    </div>
  );
}
