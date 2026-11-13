// The command palette (Ctrl K): one input, a list of what is on this PC (the pages and the models of
// the catalog) and of the window's main actions (`actionEntries`), a selected row, and the keys in the
// footer. An action runs one of the window's own functions: the start of a model (whose refusal is a
// toast, as a "Load" on Models), the unload, a page with its ask, the copy of the address. A Radix dialog gives the scrim, the
// focus trap and Esc; the list is a listbox the input drives with `aria-activedescendant`, so the
// focus never leaves the field. Focus returns to whatever opened it.
import { shownQuant } from '../lib/quant';
import { ArrowRightLeft, Copy, Play, Plus, Search as SearchIcon, SlidersHorizontal, Square, TriangleAlert } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { Dialog } from 'radix-ui';
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent, RefObject } from 'react';
import { useNavigate } from 'react-router';

import { StateGlyph } from '../components/state/StateGlyph';
import { Icon } from '../components/ui/Icon';
import { Skeleton } from '../components/ui/Skeleton';
import { Kbd, Tag } from '../components/ui/Tag';
import { cn } from '../lib/cn';
import { ARROW_DOWN, ARROW_UP } from '../lib/symbols';
import { addressOf } from '../lib/address';
import { copyText } from '../lib/copyText';
import type { MessageKey } from '../i18n';
import { useI18n } from '../i18n/react';
import { useLoadModel } from '../screens/models/loadModel';
import { useGateway } from '../screens/settings/useAction';
import { useApi, useAppState, useStore } from './AppContext';
import { ALL_PAGES, modelPath, type PageInfo } from './routes';
import {
  MAX_MODEL_RESULTS,
  SUGGESTED_MODELS,
  actionEntries,
  filterEntries,
  modelEntries,
  pageEntries,
  recommendationEntry,
  type ActionWords,
  type PaletteEntry,
  type PaletteRun,
  type SectionId,
} from './paletteItems';

/** The name of each settings section the palette opens, and the words it is found by. */
const SECTION_WORDS: Readonly<Record<SectionId, readonly [MessageKey, MessageKey]>> = {
  general: ['settings.nav.general', 'palette.keywords.general'],
  appearance: ['settings.nav.appearance', 'palette.keywords.appearance'],
  connection: ['settings.nav.connection', 'palette.keywords.connection'],
  cache: ['settings.nav.sleep', 'palette.keywords.cache'],
  lease: ['settings.nav.lending', 'palette.keywords.lease'],
  energy: ['settings.nav.energy', 'palette.keywords.energy'],
  credentials: ['settings.nav.credentials', 'palette.keywords.credentials'],
  api: ['settings.nav.api', 'palette.keywords.api'],
  diagnostics: ['settings.nav.diagnostics', 'palette.keywords.diagnostics'],
  gateway: ['settings.nav.gateway', 'palette.keywords.gateway'],
};

/** The icon of an action, by what it does. */
function actionIcon(entry: Extract<PaletteEntry, { kind: 'action' }>): LucideIcon {
  if (entry.run.kind === 'stop') return Square;
  if (entry.run.kind === 'copyAddress') return Copy;
  if (entry.run.kind === 'start') return entry.id.startsWith('action:switch:') ? ArrowRightLeft : Play;
  return entry.id === 'action:add' ? Plus : SlidersHorizontal;
}

const SHORTCUT_OF: Readonly<Record<string, 'nav.shortcutHome' | 'nav.shortcutModels'>> = {
  '/': 'nav.shortcutHome',
  '/models': 'nav.shortcutModels',
};

const SECTION = 'px-2.5 pt-2.5 pb-1 text-xs font-medium text-fg-3';
const ROW =
  'grid h-10 w-full cursor-pointer grid-cols-[16px_minmax(0,1fr)_auto_auto] items-center gap-3 rounded-lg px-2.5 text-left aria-selected:bg-surface-2';

interface RowProps {
  readonly entry: PaletteEntry;
  readonly id: string;
  readonly selected: boolean;
  readonly onChoose: () => void;
  readonly onHover: () => void;
}

function Row({ entry, id, selected, onChoose, onHover }: RowProps) {
  const { t, dynamic, format } = useI18n();
  const shortcut = entry.kind === 'page' ? SHORTCUT_OF[entry.page.path] : undefined;
  const bytes = entry.kind === 'model' ? entry.row.artifact_bytes : null;
  return (
    // The row is an option of a listbox the input drives; it takes the pointer, never the focus.
    // eslint-disable-next-line jsx-a11y/click-events-have-key-events
    <div role="option" id={id} aria-selected={selected} tabIndex={-1} onClick={onChoose} onMouseMove={onHover} className={ROW}>
      {entry.kind === 'page' ? (
        <Icon icon={entry.page.icon} className="text-fg-2" />
      ) : entry.kind === 'action' ? (
        <Icon icon={actionIcon(entry)} className="text-fg-2" />
      ) : (
        <StateGlyph name={entry.running ? 'ready' : 'stopped'} />
      )}
      <span className="flex min-w-0 items-baseline gap-2.5">
        <span className="truncate font-medium text-fg">
          {entry.kind === 'page' ? dynamic(entry.page.title) : entry.kind === 'action' ? entry.label : entry.row.display_name || entry.row.key}
        </span>
        {entry.kind === 'model' && entry.row.display_name !== '' ? (
          <span className="truncate font-mono text-code text-fg-3 max-[639px]:hidden">{entry.row.key}</span>
        ) : null}
      </span>
      <span className="flex items-center gap-2.5">
        {entry.kind === 'model' && shownQuant(entry.row) !== '' ? <Tag className="max-[639px]:hidden">{shownQuant(entry.row)}</Tag> : null}
        {bytes === null ? null : <span className="text-fg-2 tabular-nums">{format.bytes(bytes)}</span>}
        {shortcut === undefined ? null : <Kbd aria-hidden="true">{t(shortcut)}</Kbd>}
      </span>
      <span aria-hidden="true" className={cn('min-w-14 text-right text-xs text-fg-3', !selected && 'invisible')}>
        {t('palette.open')}
      </span>
    </div>
  );
}

function Skeletons({ label }: { readonly label: string }) {
  return (
    <div aria-busy="true" aria-label={label} role="group" className="grid gap-1">
      {[0, 1, 2].map((index) => (
        <div key={index} className="grid h-10 grid-cols-[16px_minmax(0,1fr)_64px] items-center gap-3 px-2.5">
          <Skeleton className="size-4 rounded-full" />
          <Skeleton className={cn('h-2.5', index === 1 ? 'w-1/2' : 'w-2/3')} />
          <Skeleton className="h-2.5" />
        </div>
      ))}
    </div>
  );
}

interface BodyProps {
  readonly onChoose: (path: string, state?: unknown) => void;
  readonly onRun: (run: PaletteRun) => void;
  /** Whether the address for apps is known, so that it can be copied. */
  readonly canCopy: boolean;
}

/** Everything inside the dialog; it mounts when the palette opens, so a new opening starts empty. */
function PaletteBody({ onChoose, onRun, canCopy }: BodyProps) {
  const { t, tn, dynamic } = useI18n();
  const base = useId();
  const dashboard = useAppState((state) => state.dashboard);
  const connection = useAppState((state) => state.connection);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const pages = useMemo(() => {
    const labelOf = (page: PageInfo): string => dynamic(page.title);
    return filterEntries([...pageEntries(ALL_PAGES, labelOf), recommendationEntry(labelOf)], query);
  }, [dynamic, query]);
  const foundModels = useMemo(() => filterEntries(modelEntries(dashboard), query), [dashboard, query]);
  const models = useMemo(() => foundModels.slice(0, query.trim() === '' ? SUGGESTED_MODELS : MAX_MODEL_RESULTS), [foundModels, query]);
  // The models the empty palette does not list are said, so the person knows to type (WIN-230).
  const moreModels = query.trim() === '' ? foundModels.length - models.length : 0;
  const actions = useMemo(() => {
    const words: ActionWords = {
      start: (model) => t('palette.action.start', { model }),
      stop: (model) => t('palette.action.stop', { model }),
      switchTo: (model) => t('palette.action.switchTo', { model }),
      startWords: t('palette.action.startWords'),
      stopWords: t('palette.action.stopWords'),
      add: t('palette.action.add'),
      addWords: t('palette.action.addWords'),
      copyAddress: t('palette.action.copyAddress'),
      copyWords: t('palette.action.copyWords'),
      section: (id) => t('palette.action.section', { section: dynamic(SECTION_WORDS[id][0]) }),
      sectionWords: (id) => dynamic(SECTION_WORDS[id][1]),
    };
    const all = actionEntries(dashboard, words, canCopy);
    const listed = query.trim() === '' ? all.filter((entry) => entry.kind !== 'action' || !entry.onQuery) : all;
    return filterEntries(listed, query);
  }, [dashboard, canCopy, query, t, dynamic]);
  const flat = useMemo(() => [...pages, ...models, ...actions], [pages, models, actions]);
  const loading = dashboard === null && connection !== 'gone';
  const offline = dashboard === null && connection === 'gone';
  const optionId = (index: number): string => `${base}-option-${String(index)}`;
  const current = flat.length === 0 ? 0 : Math.min(active, flat.length - 1);

  useEffect(() => {
    document.getElementById(optionId(current))?.scrollIntoView({ block: 'nearest' });
    // The id comes from `base` and the index; scrolling only follows the selection.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current, flat.length]);

  const choose = (entry: PaletteEntry | undefined): void => {
    if (entry === undefined) return;
    if (entry.kind === 'page') onChoose(entry.page.path, entry.state);
    else if (entry.kind === 'action') onRun(entry.run);
    else onChoose(modelPath(entry.row.key));
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>): void => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (flat.length === 0) return;
      const step = event.key === 'ArrowDown' ? 1 : -1;
      setActive((current + step + flat.length) % flat.length);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      choose(flat[current]);
    }
  };

  const rows = (entries: readonly PaletteEntry[], offset: number) =>
    entries.map((entry, index) => (
      <Row
        key={entry.id}
        entry={entry}
        id={optionId(offset + index)}
        selected={offset + index === current}
        onChoose={() => {
          choose(entry);
        }}
        onHover={() => {
          setActive(offset + index);
        }}
      />
    ));
  const pagesLabel = `${base}-pages`;
  const modelsLabel = `${base}-models`;
  const actionsLabel = `${base}-actions`;
  return (
    <>
      <Dialog.Title className="sr-only">{t('palette.title')}</Dialog.Title>
      <div className="flex h-[52px] items-center gap-2.5 border-b border-line px-4">
        <Icon icon={SearchIcon} className="text-fg-3" />
        <input
          ref={inputRef}
          role="combobox"
          aria-expanded="true"
          aria-controls={`${base}-list`}
          aria-activedescendant={flat.length === 0 ? undefined : optionId(current)}
          aria-autocomplete="list"
          aria-label={t('palette.title')}
          placeholder={t('palette.placeholder')}
          autoComplete="off"
          spellCheck={false}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setActive(0);
          }}
          onKeyDown={onKeyDown}
          className="min-w-0 flex-1 bg-transparent text-md text-fg outline-none placeholder:text-fg-3"
        />
        <Tag className="max-[639px]:hidden">{t('palette.context')}</Tag>
      </div>
      <div id={`${base}-list`} role="listbox" aria-label={t('palette.title')} className="max-h-[min(420px,calc(100vh-320px))] min-h-[72px] overflow-y-auto p-1.5">
        {pages.length === 0 ? null : (
          <div role="group" aria-labelledby={pagesLabel}>
            <div id={pagesLabel} className={SECTION}>
              {t('palette.pages')}
            </div>
            {rows(pages, 0)}
          </div>
        )}
        {models.length === 0 && !loading ? null : (
          <div role="group" aria-labelledby={modelsLabel}>
            <div id={modelsLabel} className={SECTION}>
              {t('palette.models')}
            </div>
            {loading ? <Skeletons label={t('palette.loading')} /> : rows(models, pages.length)}
            {moreModels > 0 ? <p className="m-0 px-2.5 py-1.5 text-xs text-fg-3">{tn('palette.more', moreModels)}</p> : null}
          </div>
        )}
        {actions.length === 0 ? null : (
          <div role="group" aria-labelledby={actionsLabel}>
            <div id={actionsLabel} className={SECTION}>
              {t('palette.actions')}
            </div>
            {rows(actions, pages.length + models.length)}
          </div>
        )}
        {flat.length === 0 && !loading ? (
          <p className="m-0 px-2.5 py-3 text-fg-2">{t('palette.empty', { query: query.trim() })}</p>
        ) : null}
        {offline ? (
          <p className="m-0 flex items-start gap-2 px-2.5 py-2 text-xs text-fg-3">
            <Icon icon={TriangleAlert} size={14} className="mt-0.5 text-warn" />
            {t('palette.offline')}
          </p>
        ) : null}
      </div>
      <div role="status" className="sr-only">
        {tn('palette.results', flat.length)}
      </div>
      <div className="flex h-10 items-center gap-4 border-t border-line bg-panel px-4 text-xs text-fg-3">
        <span className="flex items-center gap-1">
          <Kbd>{ARROW_UP}</Kbd>
          <Kbd>{ARROW_DOWN}</Kbd>
          <span className="ml-1">{t('palette.move')}</span>
        </span>
        <span className="ml-auto flex items-center gap-1.5">
          <Kbd>{t('palette.keyEnter')}</Kbd>
          {t('palette.choose')}
        </span>
        <span className="flex items-center gap-1.5">
          <Kbd>{t('palette.keyEscape')}</Kbd>
          {t('palette.close')}
        </span>
      </div>
    </>
  );
}

interface PaletteProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** What had the focus when the palette opened; it gets it back. */
  readonly opener: RefObject<HTMLElement | null>;
}

/** The palette dialog. */
export function Palette({ open, onOpenChange, opener }: PaletteProps) {
  const navigate = useNavigate();
  const api = useApi();
  const store = useStore();
  const { load } = useLoadModel();
  const gateway = useGateway();
  const known = gateway ?? null;
  // The palette is closed first; what the action does next is the window's own function.
  const run = (action: PaletteRun): void => {
    onOpenChange(false);
    if (action.kind === 'go') void navigate(action.path, { state: action.state });
    else if (action.kind === 'start') void load(action.model);
    else if (action.kind === 'stop') {
      api.dispatch({ action: 'control', command: { action: 'unload' } }).catch(() => {
        // The call was refused and nothing stopped: the toast passes (WIN-271).
        store.dispatch({ kind: 'toast', toast: { kind: 'bad', title: 'palette.action.stopFailed', passes: true } });
      });
    } else if (known !== null) {
      void copyText(addressOf(known)).then(() => {
        store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'palette.action.copied' } });
      });
    }
  };
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-(--ib-z-scrim) bg-scrim data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-exit)_var(--ib-ease-in)_forwards]" />
        <Dialog.Content
          aria-describedby={undefined}
          onCloseAutoFocus={(event) => {
            // There is no trigger for Radix to return to: the opener is ours to remember.
            event.preventDefault();
            opener.current?.focus();
          }}
          className="fixed top-[120px] left-1/2 z-(--ib-z-scrim) w-[min(var(--ib-palette-w),calc(100vw-32px))] -translate-x-1/2 overflow-hidden rounded-xl bg-surface shadow-pop outline-none data-[state=closed]:animate-[ib-leave_var(--ib-duration-exit)_var(--ib-ease-in)_forwards] data-[state=open]:animate-enter"
        >
          <PaletteBody
            onChoose={(path, state) => {
              onOpenChange(false);
              void navigate(path, state === undefined ? undefined : { state });
            }}
            onRun={run}
            canCopy={known !== null}
          />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
