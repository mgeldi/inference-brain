// The Models screen (models.html): every model of the catalog, as cards or as a list, with a
// verdict in words on whether it fits this PC. What it shows is what the daemon serves: the rows
// and their estimates from the dashboard, the card and the memory from the hardware it reports, the
// downloads from the product service's jobs. A card opens its model's page.
import { Layers, Plus } from 'lucide-react';
import { useDeferredValue, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { useApi, useAppState, useLive, useStore } from '../../app/AppContext';
import { asksToAdd } from '../../app/paletteItems';
import { ENGINES, WIZARD, modelPath } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { EmptyState } from '../../components/ui/EmptyState';
import { Skeleton } from '../../components/ui/Skeleton';
import { Tabs, TabsContent } from '../../components/ui/Tabs';
import { useI18n } from '../../i18n/react';
import type { Recipe } from '../../api/recipes';
import { Suggestions } from '../recipes/Suggestions';
import { AddModelSheet, type HubStart } from './AddModelSheet';
import { ArchiveDialog } from './ArchiveDialog';
import { Legend } from './Legend';
import { ModelCards } from './ModelCards';
import { ModelList } from './ModelList';
import { ModelsHead } from './ModelsHead';
import { RemoveModelDialog } from './RemoveModelDialog';
import { Toolbar } from './Toolbar';
import { buildItems, machineOf, type ModelItem } from './items';
import { countsOf, FILTERS, narrow, ordered, shownFilter, type Filter } from './list';
import { useArchiveModel, fallbackKeyOf } from './useArchiveModel';
import { useLoadModel } from './loadModel';
import { useRemoveModel } from './useRemoveModel';
import { HubDownloads, hubDownloadsOf } from './HubDownloads';
import { InterruptedDownload } from './InterruptedDownload';
import { useServedModels } from './useServedModels';
import { useSetDefault } from './useSetDefault';
import { MIB_PER_GIB } from '../../lib/size';

const FALLBACK_MARK_GB = 32;

function Skeletons() {
  return (
    <div aria-hidden="true" className="ib-model-cards grid grid-cols-3 gap-4 max-[1279px]:grid-cols-2 max-[719px]:grid-cols-1">
      {[0, 1, 2, 3, 4, 5].map((index) => (
        <div key={index} className="grid h-[164px] content-start gap-3 rounded-xl border border-line bg-surface p-4">
          <Skeleton className="h-5 w-2/3" />
          <Skeleton className="h-1.5 w-full" />
          <Skeleton className="h-4 w-1/2" />
        </div>
      ))}
    </div>
  );
}

export function ModelsScreen() {
  const i18n = useI18n();
  const { t, tn, locale } = i18n;
  const api = useApi();
  const store = useStore();
  const navigate = useNavigate();
  // The parts the list reads: the screen renders for these and not for the board's other figures,
  // which move on every tick.
  const served = useServedModels();
  const product = useAppState((state) => state.product);
  const connection = useAppState((state) => state.connection);
  const view = useAppState((state) => state.prefs?.models_view ?? 'cards');
  const sort = useAppState((state) => state.prefs?.models_sort ?? 'recommended');
  const [filter, setFilter] = useState<Filter>('all');
  const [query, setQuery] = useState('');
  const [adding, setAdding] = useState(false);
  const [start, setStart] = useState<HubStart | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const search = useDeferredValue(query);
  const { loading, load } = useLoadModel();
  const removal = useRemoveModel();
  const setDefault = useSetDefault();

  const live = useLive();
  const machine = useMemo(() => (served === null ? null : machineOf(served, product)), [served, product]);
  const items = useMemo(
    () => (served === null ? null : buildItems({ dashboard: served, product, live })),
    [served, product, live],
  );
  const counts = useMemo(() => countsOf(items ?? []), [items]);
  // The filter as the control shows it: one whose last row is gone ("Needs attention" emptied, the
  // last archived card restored) is not offered, and the screen stands on "All" instead.
  const current = useMemo(() => shownFilter(counts, filter), [counts, filter]);
  const shown = useMemo(
    () => (items === null ? [] : ordered(narrow(items, current, search), sort, locale)),
    [items, current, search, sort, locale],
  );
  const taken = useMemo(() => new Set((items ?? []).map((item) => item.key)), [items]);
  // What the models on this PC take: an archived card's file is not one of them.
  const bytes = useMemo(() => (items ?? []).reduce((sum, item) => sum + (item.archived ? 0 : (item.row.artifact_bytes ?? 0)), 0), [items]);
  const gpuMib = machine?.gpuMib ?? null;
  const markGb = gpuMib === null ? FALLBACK_MARK_GB : gpuMib / MIB_PER_GIB;
  // The archive: the dialog's row, and the fallback model the entry names as its reason.
  const fallbackKey = useCallback(() => fallbackKeyOf(product, served?.models.models ?? []), [product, served]);
  const archive = useArchiveModel(fallbackKey);
  const rows = served?.models.models ?? [];

  const openAdd = (): void => {
    const active = document.activeElement;
    opener.current = active instanceof HTMLElement ? active : null;
    setStart(null);
    setAdding(true);
  };
  // The palette's "Add a model …" lands here asking for the panel; the ask is taken back once it is
  // open, so the back button does not open it a second time.
  const location = useLocation();
  const askedToAdd = asksToAdd(location.state);
  useEffect(() => {
    if (!askedToAdd) return;
    setStart(null);
    setAdding(true);
    void navigate(location.pathname, { replace: true, state: null });
  }, [askedToAdd, location.pathname, navigate]);
  /** Opens "Add model" on the Hugging Face tab: for a suggestion's own repository, or for a search of the person's own. */
  const openHub = (from: HubStart): void => {
    openAdd();
    setStart(from);
  };
  const openModel = (item: ModelItem): void => {
    void navigate(modelPath(item.key));
  };
  const cancelDownload = (item: ModelItem): void => {
    if (item.download !== null) void api.cancelJob(item.download.job.id).catch(() => undefined);
  };
  const shownDownloads = new Set((items ?? []).flatMap((item) => (item.download === null ? [] : [item.download.job.id])));
  const hubDownloads = hubDownloadsOf(product?.jobs ?? [], shownDownloads);

  return (
    <div className="ib-page-frame pt-(--ib-content-pad-top) pb-12">
      {/* The head counts the models that are on this PC: an archived card is a card, not a model. */}
      <ModelsHead count={items === null ? 0 : counts.all} bytes={bytes} machine={machine} showAdd={items === null || items.length > 0} onAdd={openAdd} />
      <HubDownloads
        downloads={hubDownloads}
        onCancel={(job) => {
          void api.cancelJob(job.id).catch(() => undefined);
        }}
      />
      <InterruptedDownload jobs={product?.jobs ?? null} rows={rows} />
      {items === null ? (
        connection === 'gone' || connection === 'lost' ? (
          <EmptyState icon={Layers} title={t('models.title')} description={t('models.waiting')} />
        ) : (
          <div aria-busy="true">
            <span className="sr-only">{t('models.loading')}</span>
            <Skeletons />
          </div>
        )
      ) : items.length === 0 ? (
        <EmptyState
          icon={Layers}
          title={t('models.empty.title')}
          description={t('models.empty.body')}
          actions={
            <>
              <Button variant="primary" icon={Plus} onClick={openAdd}>
                {t('models.add')}
              </Button>
              <Button variant="ghost" onClick={() => { void navigate(WIZARD.path); }}>
                {t('models.empty.wizard')}
              </Button>
            </>
          }
        />
      ) : (
        <Tabs
          value={current}
          onValueChange={(next) => {
            const chosen = FILTERS.find((candidate) => candidate === next);
            if (chosen !== undefined) setFilter(chosen);
          }}
        >
          <Toolbar
            counts={counts}
            query={query}
            sort={sort}
            view={view}
            onQuery={setQuery}
            onSort={(next) => {
              void store.setPrefs({ models_sort: next });
            }}
            onView={(next) => {
              void store.setPrefs({ models_view: next });
            }}
          />
          <TabsContent value={current} tabIndex={-1} className="outline-none">
            <span className="sr-only" role="status">
              {tn('models.results', shown.length)}
            </span>
            {shown.length === 0 ? (
              <EmptyState
                className="min-h-[220px]"
                icon={Layers}
                title={t('models.none.title')}
                description={search.trim() === '' ? t('models.none.bodyFilter') : t('models.none.body', { query: search.trim() })}
                actions={
                  <Button
                    onClick={() => {
                      setFilter('all');
                      setQuery('');
                    }}
                  >
                    {t('models.none.clear')}
                  </Button>
                }
              />
            ) : view === 'cards' ? (
              <>
                <ModelCards
                  items={shown}
                  live={live}
                  markGb={markGb}
                  loading={loading}
                  onOpen={openModel}
                  onLoad={(item) => {
                    void load(item.key);
                  }}
                  onSetUp={() => {
                    void navigate(ENGINES.path);
                  }}
                  onCancel={cancelDownload}
                  onRemove={removal.ask}
                  onSetDefault={setDefault}
                  onArchive={archive.ask}
                  onDownloadAgain={(item) => {
                    void archive.downloadAgain(item);
                  }}
                  onChooseFile={(item) => {
                    void archive.chooseFile(item);
                  }}
                  fallbackKey={fallbackKey}
                />
                {/* Archived cards draw no bars: the bar legend has nothing to explain in the Archive filter. */}
                {current === 'archive' ? null : <Legend markGb={markGb} className="mt-3" />}
              </>
            ) : (
              <ModelList
                items={shown}
                live={live}
                markGb={markGb}
                loading={loading}
                onOpen={openModel}
                onLoad={(item) => {
                  void load(item.key);
                }}
                onSetUp={() => {
                  void navigate(ENGINES.path);
                }}
                onRemove={removal.ask}
                onSetDefault={setDefault}
                onArchive={archive.ask}
                onDownloadAgain={(item) => {
                  void archive.downloadAgain(item);
                }}
                onChooseFile={(item) => {
                  void archive.chooseFile(item);
                }}
                fallbackKey={fallbackKey}
              />
            )}
          </TabsContent>
        </Tabs>
      )}
      {items === null ? null : (
        <Suggestions
          items={items}
          gpuMib={gpuMib}
          onGet={(recipe: Recipe) => {
            openHub({ target: { repo: recipe.model, file: recipe.file } });
          }}
          onOpen={openModel}
          onBrowse={() => {
            openHub({ target: null });
          }}
          pairs={product?.pairs.lists ?? []}
          jobs={product?.jobs ?? []}
          onGetPair={(pair) => {
            openHub({ target: { repo: pair.repo, file: pair.file } });
          }}
        />
      )}
      <AddModelSheet open={adding} onOpenChange={setAdding} taken={taken} opener={opener} start={start} />
      {archive.asking === null ? null : (
        <ArchiveDialog
          item={archive.asking}
          rows={rows}
          settings={product?.catalog.settings ?? null}
          productDir={product?.paths.models ?? ''}
          onArchive={archive.archive}
          onClose={archive.close}
          onCloseAutoFocus={archive.restoreFocus(archive.asking.key)}
        />
      )}
      {removal.removing === null ? null : (
        <RemoveModelDialog
          item={removal.removing}
          onRemove={removal.remove}
          onClose={removal.close}
          onCloseAutoFocus={removal.restoreFocus(removal.removing.key)}
        />
      )}
    </div>
  );
}
