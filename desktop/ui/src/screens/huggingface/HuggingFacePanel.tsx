// The Hugging Face part of "Add a model" and of the wizard's model step: one panel, the same in
// both. It is the whole path from a few words to a verified file that is a model of the catalog:
// say what is contacted, search (only when asked), see what was found and how it sits on this PC,
// open one repository to read its licence and choose a quant, download with progress and a way to
// stop it, and read how the check of the file ended. Everything the hub is asked goes through the
// product service as two actions; nothing here talks to the network.
import { Globe } from 'lucide-react';

import { useAppState } from '../../app/AppContext';
import { InlineEmpty } from '../../components/ui/EmptyState';
import { Icon } from '../../components/ui/Icon';
import { Skeleton } from '../../components/ui/Skeleton';
import { FieldMessage } from '../../components/ui/Field';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import { DownloadView } from './DownloadView';
import { ReleasePicker } from './ReleasePicker';
import { RepoDetail } from './RepoDetail';
import { Results } from './Results';
import { SearchBar } from './SearchBar';
import { TokenField } from './TokenField';
import { gpuGbOf, ramGbOf } from './model';
import type { HuggingFace, Target } from './useHuggingFace';

const FALLBACK_MARK_GB = 32;

interface HuggingFacePanelProps {
  readonly hf: HuggingFace;
  readonly catalogTarget?: Target | null;
  /** Closes what holds the panel; offered once a file has been added. */
  readonly onDone?: () => void;
  /** Where the download button of an open repository is drawn; `elsewhere` leaves it to the holder (a footer). */
  readonly offer?: 'inline' | 'elsewhere';
  readonly className?: string;
}

function Notice() {
  const { t } = useI18n();
  return (
    <p className="m-0 flex items-start gap-2 text-xs leading-[18px] text-fg-3">
      <Icon icon={Globe} size={14} className="mt-0.5" />
      <span>
        <b className="font-medium text-fg-2">{t('hf.notice.lead')} </b>
        {t('hf.notice.body')}
      </span>
    </p>
  );
}

function Searching() {
  const { t } = useI18n();
  return (
    <div aria-busy="true" className="grid gap-2.5">
      <span role="status" className="text-xs text-fg-3">
        {t('hf.searching')}
      </span>
      <div aria-hidden="true" className="grid gap-px overflow-hidden rounded-xl border border-line bg-line">
        {[0, 1, 2].map((index) => (
          <div key={index} className="grid gap-2 bg-surface px-4 py-3">
            <Skeleton className="h-4 w-1/2" />
            <Skeleton className="h-3 w-1/3" />
            <Skeleton className="h-1.5 w-full" />
          </div>
        ))}
      </div>
    </div>
  );
}

function Idle() {
  const { t } = useI18n();
  return (
    <InlineEmpty className="min-h-[96px] content-center gap-1">
      <span className="block">{t('hf.idle.title')}</span>
      <span className="mt-1 block text-xs">{t('hf.idle.body')}</span>
    </InlineEmpty>
  );
}

function Failed({ words, onRetry }: { readonly words: string; readonly onRetry: () => void }) {
  const { t } = useI18n();
  return (
    <div role="alert" className="grid gap-2">
      <FieldMessage tone="error">{words === '' ? t('hf.failed.none') : t('hf.failed.words', { words })}</FieldMessage>
      <Button className="w-fit" onClick={onRetry}>
        {t('hf.failed.retry')}
      </Button>
    </div>
  );
}

function Body({ hf, offer, target }: { readonly target: Target | null; readonly hf: HuggingFace; readonly offer: 'inline' | 'elsewhere' }) {
  const { t } = useI18n();
  const dashboard = useAppState((state) => state.dashboard);
  const product = useAppState((state) => state.product);
  const { search } = hf;
  const gpuGb = gpuGbOf(dashboard?.gpu?.memory_total_mib, product?.hardware.gpu[0]?.memory_mib);
  const ramGb = ramGbOf(dashboard?.host?.memory_total_mib, product?.hardware.memory_bytes);
  switch (search.phase) {
    case 'idle':
    case 'invalid':
      return <Idle />;
    case 'searching':
      return <Searching />;
    case 'cancelled':
      return <InlineEmpty className="min-h-[96px] content-center">{t('hf.cancelled')}</InlineEmpty>;
    case 'failed':
      return <Failed words={search.words} onRetry={target === null ? hf.runSearch : () => { hf.seek(target); }} />;
    case 'done':
      if (target !== null && (hf.open === null || (hf.open.model_folder !== null && hf.open.model_folder.engine !== hf.engine))) {
        return <InlineEmpty>{t('hf.catalogUnavailable', { file: target.file })}</InlineEmpty>;
      }
      return hf.open === null ? (
        <Results
          query={search.hits.query}
          returnTo={hf.returnTo}
          repos={search.hits.repos}
          gpuGb={gpuGb}
          ramGb={ramGb}
          markGb={gpuGb ?? FALLBACK_MARK_GB}
          onOpen={hf.openRepo}
        />
      ) : (
        <RepoDetail repo={hf.open} hf={hf} offer={offer} catalogTarget={target} />
      );
  }
}

/** The panel. A download in view takes the whole of it: nothing else can be started under it. */
export function HuggingFacePanel({ hf, onDone, offer = 'inline', className, catalogTarget = null }: HuggingFacePanelProps) {
  const { t } = useI18n();
  const hits = hf.search.phase === 'done' ? hf.search.hits : null;
  const watching = hf.run !== null;
  // An open repository or a download takes the panel: the search is above the list, not above a decision.
  const searching = !watching && hf.open === null && catalogTarget === null;
  return (
    <div className={cn('grid min-w-0 content-start gap-5', className)}>
      {searching ? (
        <>
          <Notice />
          <SearchBar hf={hf} />
          <ReleasePicker hf={hf} />
          <TokenField token={hf.token} note={hits?.token_note ?? null} />
        </>
      ) : null}
      <div aria-label={t('hf.panel.label')} role="group" className="grid min-w-0 gap-3">
        {watching ? <DownloadView hf={hf} {...(onDone === undefined ? {} : { onDone })} /> : <Body hf={hf} offer={offer} target={catalogTarget} />}
      </div>
    </div>
  );
}
