// The model page (model-detail-simple.html): settings on the left, a sticky estimate on the right,
// a bar under it all with the consequence and the action. The Simple view is four controls; the
// Expert view (the next step) adds below them. The numbers on the right come from the profile
// preview while a control moves; apply is the catalog edit followed by the restart job.
import { Layers } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';
import { useNavigate, useParams } from 'react-router';

import type { ModelRow } from '../../api';
import { useApi, useAppState, useDashboard, useLive } from '../../app/AppContext';
import { MODELS } from '../../app/routes';
import { ArgvDiffDialog } from '../../components/domain/ArgvDiffDialog';
import { Button } from '../../components/ui/Button';
import { EmptyState } from '../../components/ui/EmptyState';
import { Skeleton } from '../../components/ui/Skeleton';
import { Tabs, TabsContent } from '../../components/ui/Tabs';
import { useI18n } from '../../i18n/react';
import { engineLabel } from '../engines/words';
import { ApplyBar } from './ApplyBar';
import { barOf } from './bar';
import { changesOf } from './changes';
import { DetailHead } from './DetailHead';
import { CostCard } from './CostCard';
import { EstimateRail } from './EstimateRail';
import { ExpertSection } from './ExpertSection';
import { ProvenanceSlot } from './expert/ProvenanceSlot';
import { FileCard } from './FileCard';
import { saveThenStart } from './headStart';
import { useKept, useStable } from './stable';
import { showsLiftDialog } from './lift';
import { ArchiveDialog } from '../models/ArchiveDialog';
import { buildItems } from '../models/items';
import { useArchiveModel, fallbackKeyOf } from '../models/useArchiveModel';
import { useServedModels } from '../models/useServedModels';
import { useLoadModel } from '../models/loadModel';
import { RecipeBlock } from '../recipes/RecipeBlock';
import { ModeTabs, useMode, useSetMode } from './ModeTabs';
import { SimpleCard } from './SimpleCard';
import { useModelDetail } from './useModelDetail';

const PAGE = 'ib-page-frame w-full flex-1 pt-(--ib-content-pad-top) pb-8';

/** The page of a model that is in the catalog. */
function DetailPage({ row }: { readonly row: ModelRow }) {
  const i18n = useI18n();
  const { t } = i18n;
  const detail = useModelDetail(row);
  const mode = useMode();
  const setMode = useSetMode();
  const [asking, setAsking] = useState(false);
  /** The head's start asked for the model to start once the staged edits are saved. */
  const [thenStart, setThenStart] = useState(false);
  const load = useLoadModel();
  const api = useApi();
  /** A start of this model, or the save that comes before it, has been sent and has not ended. */
  const starting = load.loading.has(row.key) || detail.apply.busy;
  const required = detail.launchDirty ? (detail.shown?.lift_required ?? null) : null;
  // The one-time arguments dialog is worth showing only when the arguments really change (F6): the
  // preview answers for every typed edit, and the row's arguments often come back as they were.
  const lift = showsLiftDialog(required) ? required : null;
  const verdict = detail.rail?.verdict.kind ?? null;
  // A new name or new names for apps alone say nothing of the launch: the estimate neither holds them back nor is a reason to refuse them.
  const namesOnly = !detail.launchDirty && (detail.identity.name !== null || detail.identity.alias !== null);
  const bar = barOf(i18n, {
    running: detail.running,
    changes: changesOf(i18n, detail),
    nofit: verdict === 'nofit' && !namesOnly,
    phase: detail.apply.phase,
    restart: detail.restart,
    savesConversation: detail.savesConversation,
    held: detail.held,
    restarts: detail.restarts,
    engine: engineLabel(i18n, row.backend_kind),
  });
  const ready = namesOnly || (detail.shown !== null && detail.error === null && !detail.pending && verdict !== 'nofit');
  const canApply = bar.canApply && detail.dirty && ready;
  /** The bar's save, and the head's start after it when the head asked for one. A save that failed starts nothing. */
  const save = async (start: boolean): Promise<void> => {
    if (start) await saveThenStart(detail.save, () => load.load(row.key));
    else await detail.save();
  };
  /** "Choose file…": no picture reader was found, so the person names it, and the switch is sent again with it. */
  const chooseReader = async (): Promise<void> => {
    const file = await api.pickPath('file', { filters: [{ name: 'GGUF', extensions: ['gguf'] }, { name: 'Strata', extensions: ['strata'] }, { name: t('models.addSheet.allFiles'), extensions: ['*'] }] }).catch(() => null);
    if (file !== null) await detail.save(file);
  };
  /** What the bar's apply and the head's "Save and start" both do: the one-time arguments question when the arguments change, the save otherwise. */
  const run = (start: boolean): void => {
    if (lift === null) {
      void save(start);
      return;
    }
    setThenStart(start);
    setAsking(true);
  };
  const identity = detail.shown?.identity_change ?? null;
  // The archive's door on this page: the same item, dialog and actions the Models screen wires, read
  // of the served list so the plan, the gate and the archived line all speak of the same row.
  const served = useServedModels();
  const snapshot = useAppState((state) => state.product);
  const live = useLive();
  const item = useMemo(() => {
    if (served === null) return null;
    return buildItems({ dashboard: served, product: snapshot, live }).find((candidate) => candidate.key === row.key) ?? null;
  }, [served, snapshot, live, row.key]);
  const fallbackKey = useCallback(() => fallbackKeyOf(snapshot, served?.models.models ?? []), [snapshot, served]);
  const archive = useArchiveModel(fallbackKey);
  // What the head is handed is the same objects while they say the same: a step of the memory slider
  // does not draw the head (`settled.ts`).
  const startNow = useStable(() => {
    void load.load(row.key);
  });
  const saveAndStart = useStable(() => {
    run(true);
  });
  const start = useMemo(() => ({ pending: starting, canApply, startNow, saveAndStart }), [starting, canApply, startNow, saveAndStart]);
  const onArchive = useStable(() => {
    if (item !== null) archive.ask(item);
  });
  const onDownloadAgain = useStable(() => {
    if (item !== null) void archive.downloadAgain(item);
  });
  const onChooseFile = useStable(() => {
    if (item !== null) void archive.chooseFile(item);
  });
  const door = useKept(
    item === null
      ? undefined
      : { archived: item.archived, hasSource: item.row.source !== null, gate: archive.gate(item), onArchive, onDownloadAgain, onChooseFile },
  );
  return (
    <div className="flex min-h-full flex-col">
      <div className={`@container ${PAGE}`}>
        <DetailHead detail={detail} model={detail.name} archive={door} start={start} />
        <div className="ib-detail-columns grid gap-(--ib-gap) @min-[760px]:grid-cols-[minmax(0,1fr)_var(--ib-rail-w)] @min-[760px]:items-start">
          <Tabs value={mode} onValueChange={setMode} className="min-w-0">
            <ModeTabs />
            <TabsContent value={mode} tabIndex={-1} className="outline-none">
              {mode === 'expert' ? <ExpertSection detail={detail} /> : null}
              <SimpleCard detail={detail} />
              <ProvenanceSlot>
                <RecipeBlock detail={detail} />
              </ProvenanceSlot>
            </TabsContent>
          </Tabs>
          <aside className="grid min-w-0 gap-(--ib-gap) @min-[760px]:sticky @min-[760px]:top-6">
            <EstimateRail detail={detail} />
            <CostCard row={row} plain={mode !== 'expert'} />
            <FileCard row={row} />
          </aside>
        </div>
      </div>
      <ApplyBar
        bar={bar}
        dirty={detail.dirty}
        canApply={canApply}
        onDiscard={detail.discard}
        onApply={() => {
          run(false);
        }}
        onChooseFile={() => {
          void chooseReader();
        }}
        onOpenLogs={() => {
          void api.shell.openLogs();
        }}
      />
      {archive.asking === null ? null : (
        <ArchiveDialog
          item={archive.asking}
          rows={served?.models.models ?? []}
          settings={snapshot?.catalog.settings ?? null}
          productDir={snapshot?.paths.models ?? ''}
          onArchive={archive.archive}
          onClose={archive.close}
          onCloseAutoFocus={archive.restoreFocus(archive.asking.key)}
        />
      )}
      {lift === null ? null : (
        <ArgvDiffDialog
          open={asking}
          onOpenChange={setAsking}
          title={t('modelDetail.lift.title')}
          description={t('modelDetail.lift.description')}
          closeLabel={t('modelDetail.lift.close')}
          from={lift.from}
          to={lift.to}
          lifted={lift.lifted}
          beforeLabel={t('modelDetail.lift.before')}
          afterLabel={t('modelDetail.lift.after')}
          struckNote={t('modelDetail.lift.taken')}
          struckLabel={t('modelDetail.lift.command')}
          emptyLabel={t('modelDetail.lift.empty')}
          identityTitle={t('modelDetail.lift.identity')}
          identity={
            identity === null
              ? []
              : [
                  { label: t('modelDetail.lift.profile'), changed: identity.profile_id.changed, state: t('modelDetail.lift.changed') },
                  { label: t('modelDetail.lift.cache'), changed: identity.cache_id.changed, state: t('modelDetail.lift.changed') },
                ]
          }
          confirmLabel={detail.running ? t('modelDetail.lift.confirm') : t('modelDetail.lift.confirmSave')}
          cancelLabel={t('modelDetail.lift.cancel')}
          onConfirm={() => {
            setAsking(false);
            void save(thenStart);
          }}
        />
      )}
    </div>
  );
}

function Waiting() {
  const { t } = useI18n();
  const gone = useAppState((state) => state.connection === 'gone');
  return (
    <div className={PAGE}>
      <div aria-busy={!gone} className="grid gap-3">
        <Skeleton className="h-7 w-1/3" />
        <Skeleton className="h-4 w-1/2" />
        <p className="m-0 text-fg-3">{gone ? t('modelDetail.waiting') : t('modelDetail.loading')}</p>
      </div>
    </div>
  );
}

/** The route `models/:key`: the page of the model, or what stands in its place until there is one. */
export function ModelDetail() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const { key = '' } = useParams();
  const dashboard = useDashboard('models');
  const row = dashboard?.models.models.find((candidate) => candidate.key === key);
  if (dashboard === null) return <Waiting />;
  if (row === undefined) {
    return (
      <div className={PAGE}>
        <EmptyState
          icon={Layers}
          title={t('modelDetail.missing.title')}
          description={t('modelDetail.missing.body', { key })}
          actions={
            <Button
              variant="secondary"
              onClick={() => {
                void navigate(MODELS.path);
              }}
            >
              {t('modelDetail.missing.back')}
            </Button>
          }
        />
      </div>
    );
  }
  return <DetailPage key={row.key} row={row} />;
}
