// The models of one engine: manage its registered rows or review a specific catalog artifact.
import { ArrowLeft, ArrowRight, ExternalLink, Plus } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';

import type { ProductSnapshot } from '../../api';
import { useAppState, useDashboard } from '../../app/AppContext';
import { ENGINES, MODELS, modelPath, WIZARD } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { Card, CardHeader } from '../../components/ui/Card';
import { InlineEmpty } from '../../components/ui/EmptyState';
import { Icon } from '../../components/ui/Icon';
import { Select } from '../../components/ui/Select';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { releaseRuntimes } from '../huggingface/releaseModels';
import { readDownload, downloadStateOf } from '../models/downloadRecord';
import { AddModelSheet, type HubStart } from '../models/AddModelSheet';
import { pairOfId } from '../recipes/interruptedSetup';
import { registeredFile, registeredModels, type RegisteredEngineModel } from './registeredEngineModels';
import { backendCatalog, preferredQuant } from './backendCatalog';
import { familyOf } from './model';
import { familyName } from './words';

type Entry = ReturnType<typeof backendCatalog>[number];
type Selection = { readonly hub: HubStart } | { readonly vllm: string };
const LINK = 'inline-flex items-center gap-1.5 rounded-sm text-sm text-fg-2 hover:text-fg hover:underline';
const PADDING = 'px-4 py-3';
const PROVENANCE = {
  'upstream-default': 'engines.catalog.upstream-default',
  'upstream-option': 'engines.catalog.upstream-option',
  community: 'engines.catalog.community',
  project: 'engines.catalog.project',
} as const;

function reviewedPair(entry: Entry, backend: string, product: ProductSnapshot) {
  if (entry.pairId === undefined || entry.route === 'folder' || entry.route === 'vllm') return null;
  const pair = pairOfId(product.pairs.lists, entry.pairId);
  return pair?.backend === backend && pair.setup.kind === 'one_button' && pair.placement !== null && pair.placement.kind !== 'unknown' ? pair : null;
}

function groupEntries(entries: readonly Entry[]): ReadonlyMap<string, Entry[]> {
  const groups = new Map<string, Entry[]>();
  for (const entry of entries) {
    const group = groups.get(entry.label);
    if (group === undefined) groups.set(entry.label, [entry]);
    else group.push(entry);
  }
  return groups;
}

function entryId(entry: Entry): string {
  return entry.target.repo + '/' + entry.target.file;
}

interface SetupChoice { readonly entry: Entry; readonly pairId?: string; readonly existingPath?: string }

interface CatalogRowProps {
  readonly entries: readonly Entry[];
  readonly product: ProductSnapshot;
  readonly backend: string;
  readonly incompatible: boolean;
  readonly downloading: boolean;
  readonly registrations: readonly RegisteredEngineModel[];
  readonly onAdd: (choice: SetupChoice, opener: HTMLButtonElement) => void;
}

function CatalogRow({ entries, product, backend, incompatible, downloading, registrations, onAdd }: CatalogRowProps) {
  const { t } = useI18n();
  const [picked, setPicked] = useState<string | null>(null);
  const selected = entries.find((entry) => entryId(entry) === picked)
    ?? entries.filter((entry) => entry.route === 'pair' && reviewedPair(entry, backend, product) !== null).at(-1)
    ?? preferredQuant(entries, product.hardware.memory_bytes);
  if (selected === undefined) return null;
  const existing = selected.route === undefined
    ? registrations.find((row) => row.backend !== backend && row.local && registeredFile(row, selected))
    : undefined;
  const pair = existing === undefined ? reviewedPair(selected, backend, product) : null;
  const choice: SetupChoice = { entry: selected, ...(pair === null ? {} : { pairId: pair.id }),
    ...(existing === undefined ? {} : { existingPath: existing.artifact }) };
  const pairSetup = pair !== null || selected.route === 'pair' || selected.route === 'folder';
  const missingPair = selected.route === 'pair' && pair === null;
  const heldByEngine = incompatible || (!pairSetup && releaseRuntimes(product.runtimes, selected.target.release).length === 0);
  // The window stores a single resumable Hub queue. A second transfer would replace that record.
  const waitsForDownload = downloading && existing === undefined && selected.route === undefined && !pairSetup;
  return (
    <li className={PADDING}>
      <div className="flex flex-wrap items-start justify-between gap-x-5 gap-y-2">
        <div className="min-w-0 flex-1 basis-52">
          <h3 className="m-0 text-sm font-semibold text-fg">{selected.label}</h3>
          <p className="mt-0.5 mb-0 font-mono text-xs text-fg-3 [overflow-wrap:anywhere]">{selected.target.repo}</p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {entries.length > 1 ? <Select size="sm" label={t('engines.catalog.quant', { model: selected.label })}
            value={entryId(selected)} onValueChange={setPicked}
            entries={entries.map((entry) => ({ value: entryId(entry), label: entry.quant, description: t(PROVENANCE[entry.provenance]) }))} />
            : <span className="text-xs font-medium text-fg-2">{selected.quant}</span>}
          <Button size="sm" icon={Plus} disabled={heldByEngine || missingPair || waitsForDownload} aria-describedby={heldByEngine ? 'engine-availability' : waitsForDownload ? 'catalog-transfer' : undefined} onClick={(event) => { onAdd(choice, event.currentTarget); }}>
            {t(pairSetup ? 'engines.catalog.setup' : 'engines.catalog.add')}
          </Button>
        </div>
      </div>
      <div className="mt-2 flex flex-wrap items-baseline gap-x-3 gap-y-1 text-xs text-fg-3">
        {selected.target.file !== '' && <span className="font-mono [overflow-wrap:anywhere]">{selected.target.file}</span>}
        <a className="inline-flex items-center gap-1 rounded-sm hover:text-fg hover:underline" href={selected.source} rel="noopener noreferrer">
          {t(PROVENANCE[selected.provenance])}<Icon icon={ExternalLink} size={12} />
        </a>
      </div>
      {missingPair && <p className="mt-1 mb-0 text-xs text-fg-2">{t('engines.catalog.unplaced')}</p>}
    </li>
  );
}

export function EngineModelsScreen() {
  const { backend = '' } = useParams();
  return <EngineCatalogPage key={backend} backend={backend} />;
}

function EngineCatalogPage({ backend }: { readonly backend: string }) {
  const i18n = useI18n();
  const { t } = i18n;
  const navigate = useNavigate();
  const product = useAppState((state) => state.product);
  const dashboard = useDashboard('models');
  const family = familyOf(backend);
  const entries = useMemo(() => family === null ? [] : backendCatalog(backend, product?.hardware.os), [backend, family, product?.hardware.os]);
  const [selection, setSelection] = useState<Selection | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const allRows = useMemo(() => registeredModels(product, dashboard?.models.models ?? []), [product, dashboard]);
  const download = readDownload();
  const transfer = downloadStateOf(download, product?.jobs ?? [], dashboard?.models.models ?? []);
  const downloading = transfer.kind === 'listed' || transfer.kind === 'next';
  const rows = allRows.filter((row) => row.backend === backend);
  const groups = groupEntries(entries.filter((entry) => !rows.some((row) => registeredFile(row, entry))));
  const name = family === null ? backend : familyName(i18n, family.id);
  const installed = product?.runtimes.filter((runtime) => runtime.backend === backend) ?? [];
  const hardware = product?.support.find((support) => support.backend === backend)?.hardware_compatibility;
  const incompatible = hardware === 'incompatible_gpu' || hardware === 'driver_too_old';
  const needsUpdate = entries.find((entry) => releaseRuntimes(installed, entry.target.release).length === 0);
  let engineIssue: string | null = null;
  if (incompatible) engineIssue = t('engines.catalog.unsupported');
  else if (installed.length === 0) engineIssue = t('engines.catalog.noRuntime', { engine: name });
  else if (needsUpdate) {
    engineIssue = t('engines.catalog.newer', { engine: name, version: needsUpdate.target.release.version });
  }
  function add({ entry, pairId, existingPath }: SetupChoice, button: HTMLButtonElement) {
    if (product === null) return;
    opener.current = button;
    if (entry.route === 'vllm') { setSelection({ vllm: entry.target.repo }); return; }
    if (pairId !== undefined) {
      void navigate(WIZARD.path, { state: { step: 'recommend', pair: pairId } });
      return;
    }
    if (entry.route === 'pair') return;
    setSelection({ hub: { target: entry.target, ...(existingPath === undefined ? {} : { existingPath }) } });
  }
  return (
    <div className="ib-page-frame pt-(--ib-content-pad-top) pb-12">
      <Link to={ENGINES.path} state={{ backend }} className={LINK}><Icon icon={ArrowLeft} size={14} />{t('nav.engines')}</Link>
      <h1 className="mt-3 mb-6 text-xl font-semibold">{family === null ? t('engines.catalog.unknown') : t('engines.catalog.title', { engine: name })}</h1>
      {family === null ? null : product === null ? <Skeleton className="h-28" /> : (
        <div className="grid gap-6">
          <Card aria-labelledby="engine-added">
            <CardHeader level={2} title={<span id="engine-added">{t('engines.catalog.added')}</span>} />
            {rows.length === 0 ? <p className="m-0 px-4 py-3 text-sm text-fg-3">{t('engines.catalog.emptyAdded')}</p> : (
              <ul className="m-0 list-none divide-y divide-line p-0">
                {rows.map((row) => (
                  <li key={row.key}>
                    <Link to={modelPath(row.key)} className="flex items-center justify-between gap-3 rounded-sm px-4 py-3 text-fg hover:bg-hover">
                      <span className="min-w-0"><span className="block text-sm font-medium">{row.name}</span>
                        <span className="block truncate text-xs text-fg-3">{row.repo ?? row.artifact}</span></span>
                      {row.quant && <span className="shrink-0 text-xs text-fg-3">{row.quant}</span>}
                      {row.status === 'added' ? null : <span className="ml-auto whitespace-nowrap text-xs text-fg-2">{t(row.status === 'archived' ? 'engines.catalog.archived' : 'engines.catalog.unavailable')}</span>}
                      <Icon icon={ArrowRight} size={16} />
                    </Link>
                  </li>
                ))}
              </ul>
            )}
          </Card>
          <Card aria-labelledby="engine-catalog">
            <CardHeader level={2} title={<span id="engine-catalog">{t('engines.catalog.catalog')}</span>} meta={entries[0]?.target.release.group} />
            {groups.size > 0 && engineIssue !== null && (
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line bg-surface-2 px-4 py-2.5 text-sm">
                <span id="engine-availability">{engineIssue}</span>
                <Link to={ENGINES.path} state={{ backend }} className={LINK}>
                  {t('engines.catalog.manageEngine', { engine: name })}<Icon icon={ArrowRight} size={14} />
                </Link>
              </div>
            )}
            {downloading && download !== null && (
              <div id="catalog-transfer" className="flex flex-wrap items-center justify-between gap-2 border-b border-line px-4 py-2.5 text-sm">
                <span className="break-all">{t('engines.catalog.downloading', { file: download.file })}</span>
                <Link className={LINK} to={MODELS.path}>{t('engines.catalog.viewDownloads')}<Icon icon={ArrowRight} size={14} /></Link>
              </div>
            )}
            {groups.size === 0 ? <InlineEmpty className="min-h-14 px-4 py-3 text-sm">{t('engines.catalog.emptyCatalog')}</InlineEmpty> : (
              <ul className="m-0 list-none divide-y divide-line p-0">
                {[...groups.entries()].map(([label, variants]) => <CatalogRow key={backend + '/' + label} entries={variants} product={product} backend={backend} incompatible={incompatible} downloading={downloading} registrations={allRows} onAdd={add} />)}
              </ul>
            )}
          </Card>
          {selection !== null && <AddModelSheet open onOpenChange={(open) => { if (!open) setSelection(null); }}
            backend={backend} vllmModel={'vllm' in selection ? selection.vllm : null}
            start={'hub' in selection ? selection.hub : null}
            opener={opener} taken={new Set(allRows.map((row) => row.key))} />}
        </div>
      )}
    </div>
  );
}
