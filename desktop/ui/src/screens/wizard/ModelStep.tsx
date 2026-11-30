// Step four: the model. At most six cards: the suggestions (recipes with the fit worked out for this
// PC) and the models already here, each with the bar every model of the app has. "Choose a file"
// adds any GGUF file in place; it works without a single suggestion, and it is the way to use one
// whose file is not here yet. The Hugging Face search of a later step gets its place beside it.
// After the engine step the pairs of the chosen engine come first (`EnginePairs`), or a sentence that
// there is none, and "Choose" asks for what that engine reads: a GGUF file, a `.ninfer` file, a
// `.basalt` file or a folder.
// The cards are then that engine's alone, a pair already set up is taken as it is, and the Hugging
// Face search, which finds GGUF files, is offered only to an engine that reads one.
import { File, Search } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';

import type { ModelRow, Pair, ProductSnapshot } from '../../api';
import { useApi, useAppState } from '../../app/AppContext';
import { liveStateOf } from '../../app/liveState';
import { ModelCard } from '../../components/domain/ModelCard';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { Skeleton } from '../../components/ui/Skeleton';
import { Tag } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { modelsFolderOf } from '../settings/defaultModels';
import { SPACE } from '../../lib/symbols';
import type { Recipe } from '../../api/recipes';
import { useHuggingFace } from '../huggingface/useHuggingFace';
import { DEFAULT_CONTEXT, draftOf, freeTokenRefusalOf, extensionOf, nameFrom, runtimeFor } from '../models/addModel';
import { buildItems, machineOf, type ModelItem } from '../models/items';
import { wordsOfRejection } from '../engines/jobs';
import { strataRefusalOf } from '../models/finishSetup';
import { startedBy } from '../recipes/interruptedSetup';
import { useRunAction } from '../models/jobs';
import { Legend } from '../models/Legend';
import { barLabel, sizeText, tagsOf, verdictOf } from '../models/words';
import { RecipeFacts } from '../recipes/parts';
import { sizeWords, summaryOf } from '../recipes/words';
import { suggestionVerdict } from './cards';
import { entriesFor, firstChoice, leftOut, type Entry } from './choices';
import { startableRows as startable } from '../models/fault';
import { modelsFound } from './found';
import { HuggingFaceCard } from './HuggingFaceCard';
import type { Nav } from './nav';
import { engineOffers, requestOf } from './pairs';
import { backendName } from './engineWords';
import { EnginePairs } from './EnginePairs';
import { GGUF, pickFor, unreadingEngine, type PickKind } from './readers';
import { offBecause, StepHead, StepShell } from './StepShell';
import { useSuggestions } from './useWizardData';
import { WaitFailure } from './WaitFailure';
import { useWaitLimit } from './waitLimit';
import { MIB_PER_GIB } from '../../lib/size';

const FALLBACK_MARK_GB = 32;

interface CardProps {
  readonly entry: Entry;
  readonly item: ModelItem | undefined;
  readonly selected: boolean;
  readonly markGb: number;
  /** The memory of this PC's card in MiB, when the page knows it. */
  readonly gpuMib: number | null;
  readonly onSelect: (key: string) => void;
  /** Starts the download of a suggestion that is not on this PC; `null` while no engine is set up that reads it. */
  readonly onGet: ((recipe: Recipe) => void) | null;
  /** Why `onGet` is `null`; empty when the notice at the top of the step already says it. */
  readonly getWhy: string;
}

/** The suggestion's way to get its file: the Hugging Face search, already looking for its repository. */
function GetFile({ recipe, onGet, why }: { readonly recipe: Recipe; readonly onGet: ((recipe: Recipe) => void) | null; readonly why: string }) {
  const { t } = useI18n();
  return (
    <div className="relative z-1 grid justify-items-start gap-1">
      <Button
        size="sm"
        icon={Search}
        aria-label={t('hf.wizard.getNamed', { model: recipe.label })}
        disabled={onGet === null}
        aria-describedby={onGet === null && why !== '' ? `get-${recipe.id}-why` : undefined}
        onClick={() => {
          onGet?.(recipe);
        }}
      >
        {t('hf.wizard.get')}
      </Button>
      {onGet === null && why !== '' ? (
        <span id={`get-${recipe.id}-why`} className="text-fg-3">
          {why}
        </span>
      ) : null}
    </div>
  );
}

function EntryCard({ entry, item, selected, markGb, gpuMib, onSelect, onGet, getWhy }: CardProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const { recipe, row } = entry;
  const name = item?.name ?? recipe?.label ?? entry.id;
  const verdict = item === undefined ? (recipe === null ? { tone: 'idle' as const, label: t('wizard.model.verdict.unknown') } : suggestionVerdict(recipe, entry.fit, i18n)) : verdictOf(item, i18n);
  // The file's size: the served row's where the weights are here, else the recipe's own (unknown when it states none).
  const size = item === undefined ? (recipe === null ? undefined : (sizeWords(recipe, i18n) ?? undefined)) : sizeText(item, i18n);
  const description =
    recipe === null ? undefined : (
      <div className="grid gap-1.5">
        <p className="m-0">{summaryOf(recipe, i18n)}</p>
        {row === null ? <p className="m-0 text-fg-2">{t('wizard.model.notHereBody')}</p> : null}
        {row === null ? <GetFile recipe={recipe} onGet={onGet} why={getWhy} /> : null}
        <RecipeFacts recipe={recipe} fit={entry.fit} thisMib={gpuMib} />
      </div>
    );
  return (
    <ModelCard
      className="h-full"
      state={item === undefined ? 'none' : item.glyph}
      name={name}
      repo={item?.repo ?? recipe?.model ?? ''}
      stateLabel={t(row === null ? 'wizard.model.notHere' : 'wizard.model.here')}
      fit={{
        gpuGb: item?.fit.gpuGb ?? 0,
        ramGb: item?.fit.ramGb ?? 0,
        doesNotFit: item?.fit.doesNotFit ?? false,
        markGb,
        label: item === undefined ? t('wizard.model.barNone') : barLabel(item, i18n),
      }}
      verdict={verdict}
      {...(size === undefined ? {} : { sizeText: size })}
      tags={item === undefined || description !== undefined ? [] : tagsOf(item, i18n)}
      {...(description === undefined ? {} : { description })}
      selected={selected}
      action={
        entry.recommended ? <Tag strong>{t('wizard.model.recommended')}</Tag> : row === null ? undefined : <Tag>{t('wizard.model.here')}</Tag>
      }
      {...(row === null
        ? {}
        : {
            onOpen: () => {
              onSelect(row.key);
            },
          })}
    />
  );
}

/** What the picker offers for each kind: its filter (none for a folder) and the words of the row. */
const PICK = {
  gguf: { extensions: ['gguf'], body: 'wizard.model.choose.body', button: 'wizard.model.choose.button' },
  ninfer: { extensions: ['ninfer'], body: 'wizard.model.choose.bodyNinfer', button: 'wizard.model.choose.button' },
  strata: { extensions: ['gguf', 'strata'], body: 'wizard.model.choose.bodyStrata', button: 'wizard.model.choose.button' },
  basalt: { extensions: ['basalt'], body: 'wizard.model.choose.bodyBasalt', button: 'wizard.model.choose.button' },
  folder: { extensions: null, body: 'wizard.model.choose.bodyFolder', button: 'wizard.model.choose.buttonFolder' },
} as const satisfies Record<PickKind, unknown>;

/**
 * The row that adds a file or a folder in place, and tells what was found on this PC. With an engine
 * chosen it asks for what that engine reads and hands it to that engine.
 */
function ChooseFile({ product, found, engine, onAdded }: { readonly product: ProductSnapshot; readonly found: number; readonly engine: string | null; readonly onAdded: (key: string) => void }) {
  const i18n = useI18n();
  const { t, tn } = i18n;
  const api = useApi();
  const run = useRunAction();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const mounted = useRef(true);
  const alive = (): boolean => mounted.current;
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const noEngine = product.runtimes.length === 0;
  const kind = pickFor(product, engine);
  const pick = PICK[kind];
  const body = [t(pick.body), ...(found === 0 ? [] : [tn('wizard.model.choose.found', found)]), ...(noEngine ? [t('wizard.model.choose.noEngine')] : [])].join(SPACE);

  const alsoFolder = kind === 'gguf' && product.support.some((row) => row.backend === engine && row.model_formats.includes('ftw_directory'));
  const choose = async (choice: PickKind = kind): Promise<void> => {
    const pick = PICK[choice];
    const modelDir = modelsFolderOf(product);
    const path = await api
      .pickPath(pick.extensions === null ? 'folder' : 'file', {
        ...(modelDir ? { defaultPath: modelDir } : {}),
        ...(pick.extensions === null
          ? {}
          : { filters: [{ name: pick.extensions.join(' / ').toUpperCase(), extensions: [...pick.extensions] }, { name: t('models.addSheet.allFiles'), extensions: ['*'] }] }),
      })
      .catch(() => null);
    if (path === null || !alive()) return;
    // A file is handed to the engine that is set up: one that cannot start it as it is is told now, not at Loading.
    const format = extensionOf(path);
    const unreading = format === null || engine !== null ? null : unreadingEngine(product, format);
    if (unreading !== null) {
      setFailure(t('wizard.model.cannotRead', { engine: backendName(i18n, unreading) }));
      return;
    }
    const name = nameFrom(path);
    const chosenRuntime = engine === null ? undefined : product.runtimes.find((runtime) => runtime.backend === engine)?.id;
    const form = { path, name, runtimeId: chosenRuntime ?? runtimeFor(path, product.runtimes, product.support) ?? '', context: DEFAULT_CONTEXT };
    const draft = draftOf(form, product.runtimes, new Set(product.catalog.models.map((model) => model.key)));
    if (draft === null) {
      setFailure(t('wizard.model.choose.failedNone'));
      return;
    }
    setBusy(true);
    setFailure(null);
    const outcome = await run({ action: 'register_model', draft });
    if (!alive()) return;
    setBusy(false);
    if (outcome.ok) onAdded(draft.key);
    else {
      const freetoken = freeTokenRefusalOf(outcome.result);
      const strata = strataRefusalOf(outcome.result);
      if (freetoken !== null) setFailure(t('models.fit.freetokenArchitecture', { architecture: freetoken }));
      else if (strata !== null) setFailure(t(`models.addSheet.strata.${strata.reason}`, { architecture: strata.architecture }));
      else setFailure(outcome.words === '' ? t('wizard.model.choose.failedNone') : t('wizard.model.choose.failed', { words: outcome.words }));
    }
  };
  return (
    <Card className="mt-4 grid grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-4 py-3.5">
      <Icon icon={File} className="text-fg-2" />
      <b className="font-medium">{t('wizard.model.choose.title')}</b>
      <Button
        className="row-span-2"
        icon={File}
        busy={busy}
        disabled={noEngine}
        onClick={() => {
          if (!busy) void choose();
        }}
      >
        {busy ? t('wizard.model.choose.busy') : t(pick.button)}
      </Button>
      <span className="col-start-2 text-xs leading-[18px] text-fg-3">{body}</span>
      {alsoFolder ? (
        <Button className="col-start-3" disabled={busy || noEngine} onClick={() => { void choose('folder'); }}>
          {t(PICK.folder.button)}
        </Button>
      ) : null}
      {failure === null ? null : <p role="alert" className="col-[2/4] m-0 mt-1 text-xs text-bad-fg">{failure}</p>}
    </Card>
  );
}

/**
 * The setup of a pair that fits nowhere on this PC, which the person confirmed: the one button's request
 * at the place the library names for it, and the recommendation step then shows its progress. Answers
 * the words of a refusal, or `null` once the setup runs.
 */
function useSetUpAnyway(nav: Nav): (pair: Pair) => Promise<string | null> {
  const api = useApi();
  return async (pair) => {
    const request = requestOf(pair);
    if (request === null || api.pairs === undefined) return '';
    try {
      startedBy(request.id, nav.setup.track)(await api.pairs.setUp(request));
    } catch (rejection: unknown) {
      return wordsOfRejection(rejection);
    }
    nav.go('recommend');
    return null;
  };
}

interface CardsProps {
  readonly entries: readonly Entry[];
  readonly selected: string | null;
  readonly product: ProductSnapshot;
  readonly onSelect: (key: string) => void;
  readonly onGet: ((recipe: Recipe) => void) | null;
  readonly getWhy: string;
}

function Cards({ entries, selected, product, onSelect, onGet, getWhy }: CardsProps) {
  const { tn } = useI18n();
  const dashboard = useAppState((state) => state.dashboard);
  const connection = useAppState((state) => state.connection);
  const items = useMemo(() => {
    if (dashboard === null) return new Map<string, ModelItem>();
    const live = liveStateOf({ connection, dashboard, product });
    return new Map(buildItems({ dashboard, product, live }).map((item) => [item.key, item]));
  }, [dashboard, connection, product]);
  const gpuMib = dashboard === null ? null : machineOf(dashboard, product).gpuMib;
  const markGb = (gpuMib ?? FALLBACK_MARK_GB * MIB_PER_GIB) / MIB_PER_GIB;
  const hidden = leftOut(entries, startable(dashboard?.models.models ?? [], product));
  return (
    <>
      <ul className="m-0 grid list-none grid-cols-2 gap-4 p-0 max-[719px]:grid-cols-1">
        {entries.map((entry) => (
          <li key={entry.id} className="min-w-0">
            <EntryCard
              entry={entry}
              item={entry.row === null ? undefined : items.get(entry.row.key)}
              selected={entry.row !== null && entry.row.key === selected}
              markGb={markGb}
              gpuMib={gpuMib}
              onSelect={onSelect}
              onGet={onGet}
              getWhy={getWhy}
            />
          </li>
        ))}
      </ul>
      <Legend markGb={markGb} className="mt-3" />
      {hidden === 0 ? null : <Note className="mt-3">{tn('wizard.model.more', hidden)}</Note>}
    </>
  );
}

/** Step four: choose a model. */
export function ModelStep({ product, nav }: { readonly product: ProductSnapshot; readonly nav: Nav }) {
  const setUpAnyway = useSetUpAnyway(nav);
  const i18n = useI18n();
  const { t } = i18n;
  const dashboard = useAppState((state) => state.dashboard);
  const connection = useAppState((state) => state.connection);
  const suggestions = useSuggestions();
  const [pending, setPending] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const [reveal, setReveal] = useState(0);
  const panel = useRef<HTMLDivElement>(null);
  // A verified download is a model of the catalog; like a chosen file it is taken as soon as the list has it.
  // A download is added to the engine chosen on the step before (Strata packs it), and a file that
  // engine cannot run is refused before it is downloaded.
  const hf = useHuggingFace({
    engine: nav.engine,
    onAdded: ({ key }) => {
      setPending(key);
    },
  });
  // A row that cannot start as it is set up (a file Strata does not run, a folder that lacks a file) is no pick:
  // the Models screen says why and offers its ways out.
  const rows = useMemo<readonly ModelRow[]>(() => startable(dashboard?.models.models ?? [], product), [dashboard, product]);
  const { chooseModel } = nav;
  // A file that was just added is chosen as soon as the list has it.
  useEffect(() => {
    if (pending !== null && rows.some((row) => row.key === pending)) {
      chooseModel(pending);
      setPending(null);
    }
  }, [pending, rows, chooseModel]);
  // After the engine step the cards are what that engine runs: its models on this PC and its suggestions.
  const engine = nav.engine;
  const entries = useMemo(
    () => (suggestions.state === 'ready' ? entriesFor(suggestions.recipes, suggestions.fits, rows, engine) : entriesFor([], {}, rows, engine)),
    [suggestions, rows, engine],
  );
  // Exact Hub repositories can publish native Basalt and NInfer files as well as GGUF.
  const searchHelps = pickFor(product, engine) !== 'folder';
  const selected = entries.some((entry) => entry.row?.key === nav.modelKey) ? nav.modelKey : firstChoice(entries);
  const found = nav.scan.state === 'ready' ? modelsFound(nav.scan.installs) : 0;
  const hasEngine = product.runtimes.length > 0;
  // A suggestion that is not here opens the search already looking for its repository.
  const get = (recipe: Recipe): void => {
    setSearching(true);
    setReveal((count) => count + 1);
    hf.seek({ repo: recipe.model, file: recipe.file });
  };
  // The panel is below the cards; whatever opened it brings it to the top of the page.
  useEffect(() => {
    if (reveal > 0) panel.current?.scrollIntoView({ block: 'start' });
  }, [reveal]);
  // Files the wizard adds are handed to the engine that is set up: say so when it cannot start them as they are.
  // With an engine chosen the picker asks for what that engine reads, so nothing is handed to another.
  const unreading = nav.engine === null ? unreadingEngine(product, GGUF) : null;
  const reason = pending === null ? t('wizard.model.needChoice') : t('wizard.model.appearing');
  // A row that was added is listed by the background service, which starts by itself with the first
  // model; the wait for it has an end.
  const wait = useWaitLimit(pending !== null, undefined, pending);
  return (
    <StepShell
      step="model"
      onGo={nav.go}
      onBack={nav.back}
      primary={{
        label: t('wizard.model.take'),
        onClick: () => {
          if (selected === null) return;
          nav.chooseModel(selected);
          nav.next();
        },
        ...offBecause(selected === null ? reason : null),
      }}
    >
      <StepHead title={t('wizard.model.title')} lead={t('wizard.model.lead')} />
      {wait.expired ? <WaitFailure words={connection === 'connected' ? 'wizard.wait.modelUnlisted' : 'wizard.wait.model'} onRetried={wait.again} /> : null}
      {unreading === null ? null : (
        <div role="alert" className="mb-4 grid justify-items-start gap-2">
          <Note>{t('wizard.model.cannotRead', { engine: backendName(i18n, unreading) })}</Note>
          <Button
            size="sm"
            onClick={() => {
              nav.go('engine');
            }}
          >
            {t('wizard.model.backToEngine')}
          </Button>
        </div>
      )}
      {nav.engine === null ? null : <EnginePairs product={product} engine={nav.engine} onSetUp={nav.choosePair} onChoose={nav.chooseModel} onSetUpAnyway={setUpAnyway} />}
      {suggestions.state === 'loading' ? (
        <Skeleton aria-busy="true" className="h-44 w-full" />
      ) : entries.length === 0 ? (
        engineOffers(product, nav.engine) ? null : <Note>{t('wizard.model.noSuggestions')}</Note>
      ) : (
        <Cards
          entries={entries}
          selected={selected}
          product={product}
          onSelect={nav.chooseModel}
          onGet={hasEngine && unreading === null && searchHelps ? get : null}
          getWhy={unreading === null && searchHelps ? t('hf.wizard.noEngine') : ''}
        />
      )}
      {searchHelps ? (
        <HuggingFaceCard
          hf={hf}
          open={searching}
          onOpenChange={(open) => {
            setSearching(open);
            if (open) setReveal((count) => count + 1);
          }}
          frame={panel}
        />
      ) : null}
      <ChooseFile product={product} found={found} engine={nav.engine} onAdded={setPending} />
    </StepShell>
  );
}
