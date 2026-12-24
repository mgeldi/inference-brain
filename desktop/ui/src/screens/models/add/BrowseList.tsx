// The one page of "Add a model": the search field, two filters, the listed models in the order of
// what works on this PC, and under them what Hugging Face found. Typing narrows the listed models at
// once and asks nobody; Enter or the button asks Hugging Face.
import { ArrowRight, FolderOpen, Search, X } from 'lucide-react';
import { useEffect, useRef, type KeyboardEvent } from 'react';

import type { ProductSnapshot } from '../../../api';
import { useAppState } from '../../../app/AppContext';
import { Button } from '../../../components/ui/Button';
import { Checkbox } from '../../../components/ui/Checkbox';
import { InlineEmpty } from '../../../components/ui/EmptyState';
import { Field, Input } from '../../../components/ui/Field';
import { Select } from '../../../components/ui/Select';
import { useI18n } from '../../../i18n/react';
import { cn } from '../../../lib/cn';
import { blockedWords, engineOptions } from '../../engines/engineAccess';
import { engineLabel } from '../../engines/words';
import { HubNotice, HubPending } from '../../huggingface/HubView';
import { Results } from '../../huggingface/Results';
import { TokenField } from '../../huggingface/TokenField';
import { gpuGbOf, ramGbOf } from '../../huggingface/model';
import { isModelId } from '../vllmReleases';
import { FamilyRow } from './FamilyRow';
import type { FamilyRow as Row, Listing } from './families';
import { blockedEngine, orderedHits } from './hits';
import type { ModelBrowser } from './useModelBrowser';

const FALLBACK_MARK_GB = 32;
const ALL = 'all';
/** With hits of Hugging Face under them, the listed models give way after this many rows. */
const SHORT = 4;
const SECTIONS = ['ready', 'update', 'install'] as const;

/** The arrow keys move between the search field and the rows. */
function onArrow(event: KeyboardEvent<HTMLDivElement>): void {
  if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
  const stops = [...event.currentTarget.querySelectorAll<HTMLElement>('input[type="search"], [data-ib-row]')];
  const at = stops.findIndex((stop) => stop === document.activeElement);
  const next = at < 0 ? undefined : stops[at + (event.key === 'ArrowDown' ? 1 : -1)];
  if (next === undefined) return;
  event.preventDefault();
  next.focus();
}

function SearchField({ browser, focus }: { readonly browser: ModelBrowser; readonly focus: boolean }) {
  const { t } = useI18n();
  const { hf, refused } = browser;
  const frame = useRef<HTMLFormElement>(null);
  useEffect(() => {
    if (focus) frame.current?.querySelector('input')?.focus();
    // Once, as the window opens on the list.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // The busy time is the search's own and the cancel's: one button place, two buttons, and a mouse
  // that ends where it began must not find a submit button there.
  const searching = hf.busySearch;
  const words = refused === 'badLink' ? t('addModel.badLink') : refused === 'path' ? t('addModel.localPath') : hf.search.phase === 'invalid' ? t('hf.search.needQuery') : undefined;
  return (
    <form
      ref={frame}
      role="search"
      // In the window the field stays in view above the list; the setup's page scrolls as a whole.
      className={browser.local ? 'sticky -top-5 z-2 -mt-5 bg-panel pt-5 pb-2' : undefined}
      aria-label={t('addModel.search')}
      onSubmit={(event) => {
        event.preventDefault();
        browser.submit();
      }}
    >
      <Field label={t('addModel.search')} message={words} tone={words === undefined ? 'neutral' : 'error'}>
        {(control) => (
          <div className="flex flex-wrap items-start gap-1.5">
            <div className="min-w-0 flex-1 basis-60">
              <Input {...control} leading={Search} type="search" enterKeyHint="search" autoComplete="off" spellCheck={false}
                placeholder={t('addModel.placeholder')} value={hf.query}
                onChange={(event) => { hf.setQuery(event.target.value); }} />
            </div>
            {searching ? <Button icon={X} onClick={hf.cancelSearch}>{t('hf.search.cancel')}</Button>
              : <Button type="submit" icon={Search}>{t('addModel.submit')}</Button>}
          </div>
        )}
      </Field>
    </form>
  );
}

function Filters({ browser, product, onLocal }: { readonly browser: ModelBrowser; readonly product: ProductSnapshot; readonly onLocal: (() => void) | undefined }) {
  const i18n = useI18n();
  const { t } = i18n;
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
      {browser.fixedEngine !== null ? null : (
        <Select
          label={t('addModel.engine')}
          value={browser.engineFilter ?? ALL}
          onValueChange={(value) => { browser.setEngineFilter(value === ALL ? null : value); }}
          entries={[{ value: ALL, label: t('addModel.allEngines') }, ...engineOptions(product).map(({ backend, access }) => ({
            value: backend, label: engineLabel(i18n, backend),
            ...(access.state === 'blocked' ? { disabled: true, meta: blockedWords(i18n, access) } : {}),
          }))]}
        />
      )}
      <Checkbox checked={browser.fitsOnly} onCheckedChange={(next) => { browser.setFitsOnly(next === true); }} label={t('addModel.fitsOnly')} />
      {onLocal === undefined ? null : <Button icon={FolderOpen} className="ml-auto" onClick={onLocal}>{t('addModel.local')}</Button>}
    </div>
  );
}

function Rows({ browser, rows, title }: { readonly browser: ModelBrowser; readonly rows: readonly Row[]; readonly title: string }) {
  if (rows.length === 0) return null;
  return (
    <section aria-label={title} className="grid gap-2">
      <h3 className="m-0 text-sm font-semibold">{title}</h3>
      <ul className="m-0 grid list-none divide-y divide-line overflow-hidden rounded-xl border border-line bg-surface p-0 shadow-hi">
        {rows.map((row) => (
          <FamilyRow key={row.family.key} row={row} focusMe={row.family.key === browser.returnTo} onOpen={() => { browser.openFamily(row.family, row.shown); }} />
        ))}
      </ul>
    </section>
  );
}

/** Why the list is empty: only engines that do not run here have the model, nothing is listed, or the filters leave none. */
function NoneListed({ listing, query }: { readonly listing: Listing; readonly query: string }) {
  const i18n = useI18n();
  const { t } = i18n;
  const blocked = listing.hidden[0]?.choices[0];
  if (query === '') return <InlineEmpty>{t('addModel.noneFiltered')}</InlineEmpty>;
  if (blocked?.access.state !== 'blocked') return <InlineEmpty>{t('addModel.noneListed', { query })}</InlineEmpty>;
  return <InlineEmpty>{t('addModel.onlyBlocked', { query, engine: engineLabel(i18n, blocked.backend), reason: blockedWords(i18n, blocked.access) })}</InlineEmpty>;
}

function Listed({ browser, listing, short, onShowAll }: { readonly browser: ModelBrowser; readonly listing: Listing; readonly short: boolean; readonly onShowAll: () => void }) {
  const { t, tn } = useI18n();
  const query = browser.hf.query.trim();
  const { rows, hidden } = listing;
  const cut = short && rows.length > SHORT ? rows.slice(0, SHORT) : rows;
  return (
    <div className="grid gap-4">
      <span role="status" className="sr-only">{tn('addModel.listed', rows.length)}</span>
      {rows.length === 0 ? <NoneListed listing={listing} query={query} /> : null}
      {SECTIONS.map((state) => <Rows key={state} browser={browser} rows={cut.filter((row) => row.shown.state === state)} title={t(`addModel.section.${state}`)} />)}
      {cut.length === rows.length ? null : <Button size="sm" className="w-fit" onClick={onShowAll}>{t('addModel.showAll', { count: rows.length })}</Button>}
      {query !== '' || hidden.length === 0 ? null : <p className="m-0 text-xs text-fg-3">{tn('addModel.hidden', hidden.length)}</p>}
    </div>
  );
}

function HubSection({ browser, product, onReference }: { readonly browser: ModelBrowser; readonly product: ProductSnapshot; readonly onReference: ((id: string) => void) | undefined }) {
  const i18n = useI18n();
  const { t } = i18n;
  const dashboard = useAppState((state) => state.dashboard);
  const { hf } = browser;
  const { search } = hf;
  const section = useRef<HTMLElement>(null);
  // What was asked for is brought into view when it is asked and when it is answered, not when the list is drawn again.
  const seen = useRef(search.phase);
  useEffect(() => {
    if (search.phase !== seen.current && (search.phase === 'searching' || seen.current === 'searching')) section.current?.scrollIntoView({ block: 'start' });
    seen.current = search.phase;
  }, [search.phase]);
  const query = hf.query.trim();
  const hits = search.phase === 'done' ? search.hits : null;
  const gpuGb = gpuGbOf(dashboard?.gpu?.memory_total_mib, product.hardware.gpu[0]?.memory_mib);
  const ramGb = ramGbOf(dashboard?.host?.memory_total_mib, product.hardware.memory_bytes);
  // The answer to what stands in the field is under it; other words are a new question to ask.
  const asked = search.phase === 'done' ? search.hits.query : search.phase === 'idle' || search.phase === 'invalid' ? null : search.query;
  return (
    <section ref={section} aria-labelledby="add-hub" className={cn('grid gap-3 border-t border-line pt-5', browser.local && 'scroll-mt-20')}>
      <h3 id="add-hub" className="m-0 text-sm font-semibold">{t('hf.panel.label')}</h3>
      <HubNotice />
      {query === '' || query === asked || hf.busySearch ? null : (
        <Button icon={Search} data-ib-row="" className="w-fit max-w-full" onClick={browser.submit}>
          <span className="truncate">{t('addModel.askHub', { query })}</span>
        </Button>
      )}
      {onReference !== undefined && browser.references && isModelId(query) ? (
        <Button icon={ArrowRight} data-ib-row="" className="w-fit max-w-full" onClick={() => { onReference(query); }}>
          <span className="truncate">{t('addModel.addById', { id: query })}</span>
        </Button>
      ) : null}
      <HubPending hf={hf} />
      {hits === null ? null : (
        <Results
          query={hits.query}
          returnTo={hf.returnTo}
          repos={orderedHits(hits.repos, product, { engine: browser.fixedEngine ?? browser.engineFilter, fitsOnly: browser.fitsOnly, gpuGb, ramGb })}
          gpuGb={gpuGb}
          ramGb={ramGb}
          markGb={gpuGb ?? FALLBACK_MARK_GB}
          blockedOf={(repo) => {
            const blocked = blockedEngine(repo, product);
            return blocked === null ? null : `${engineLabel(i18n, blocked.backend)} ${blockedWords(i18n, blocked.access)}`;
          }}
          onOpen={hf.openRepo}
        />
      )}
      <TokenField token={hf.token} note={hits?.token_note ?? null} />
    </section>
  );
}

interface BrowseListProps {
  readonly browser: ModelBrowser;
  readonly product: ProductSnapshot;
  /** The field takes the focus as the list is drawn. */
  readonly focus: boolean;
  /** "Show all" was pressed: kept by the holder, so that coming back from a model finds the list as it was. */
  readonly all: boolean;
  readonly onShowAll: () => void;
  readonly onLocal?: (() => void) | undefined;
  readonly onReference?: ((id: string) => void) | undefined;
}

export function BrowseList({ browser, product, focus, all, onShowAll, onLocal, onReference }: BrowseListProps) {
  const { hf, listing } = browser;
  const answered = hf.search.phase === 'searching' || hf.search.phase === 'done';
  return (
    // The keys only move the focus between controls that work by themselves.
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions
    <div className="grid min-w-0 content-start gap-5" onKeyDown={onArrow}>
      <SearchField browser={browser} focus={focus} />
      <Filters browser={browser} product={product} onLocal={onLocal} />
      {listing === null ? null : <Listed browser={browser} listing={listing} short={answered && !all && hf.query.trim() !== ''} onShowAll={onShowAll} />}
      <HubSection browser={browser} product={product} onReference={onReference} />
    </div>
  );
}
