// What Hugging Face answered, as the views of "Add a model" and of the setup's model step share it:
// what is contacted and what is sent, a search under way, one that failed, and the page of the one
// repository that is open. Everything the hub is asked goes through the product service as two
// actions; nothing here talks to the network.
import { ArrowLeft, Globe } from 'lucide-react';

import { InlineEmpty } from '../../components/ui/EmptyState';
import { Icon } from '../../components/ui/Icon';
import { Skeleton } from '../../components/ui/Skeleton';
import { FieldMessage } from '../../components/ui/Field';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { DownloadView } from './DownloadView';
import { RepoDetail } from './RepoDetail';
import type { HuggingFace, Target } from './useHuggingFace';

export function HubNotice() {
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

/** A search or a lookup that has no result to draw: under way, cancelled or failed. `null` when it has one, or none was asked for. */
export function HubPending({ hf }: { readonly hf: HuggingFace }) {
  const { t } = useI18n();
  const { search, lookup } = hf;
  if (search.phase === 'searching') return <Searching />;
  if (search.phase === 'cancelled') return <InlineEmpty className="min-h-[96px] content-center">{t('hf.cancelled')}</InlineEmpty>;
  if (search.phase !== 'failed') return null;
  return (
    <div role="alert" className="grid gap-2">
      <FieldMessage tone="error">{search.words === '' ? t('hf.failed.none') : t('hf.failed.words', { words: search.words })}</FieldMessage>
      <Button
        className="w-fit"
        onClick={() => {
          if (lookup === null) hf.runSearch();
          else hf.seek(lookup);
        }}
      >
        {t('hf.failed.retry')}
      </Button>
    </div>
  );
}

interface HubPageProps {
  readonly hf: HuggingFace;
  /** The one file the page is for (an engine's catalog entry); else any of the repository. */
  readonly catalogTarget?: Target | null;
  /** Closes what holds the page; offered once a file has been added. */
  readonly onDone?: (() => void) | undefined;
  /** Where the download button of an open repository is drawn; `elsewhere` leaves it to the holder (a footer). */
  readonly offer: 'inline' | 'elsewhere';
  /** Leaves a lookup that has not found its repository yet; the repository's page has a way back of its own. */
  readonly onBack?: (() => void) | undefined;
}

/** One repository or a download. A download in view takes the whole of it: nothing else can be started under it. */
export function HubPage({ hf, onDone, offer, catalogTarget = null, onBack }: HubPageProps) {
  const { t } = useI18n();
  const wrongEngine = catalogTarget !== null && hf.open?.model_folder != null && hf.open.model_folder.engine !== hf.engine;
  return (
    <div aria-label={t('hf.panel.label')} role="group" className="grid min-w-0 content-start gap-3">
      {hf.run !== null ? <DownloadView hf={hf} {...(onDone === undefined ? {} : { onDone })} />
        : hf.open !== null && !wrongEngine ? <RepoDetail repo={hf.open} hf={hf} offer={offer} catalogTarget={catalogTarget} />
          : hf.search.phase === 'done' && catalogTarget !== null ? <InlineEmpty>{t('hf.catalogUnavailable', { file: catalogTarget.file })}</InlineEmpty>
            : (
              <>
                {onBack === undefined ? null : <div><Button variant="ghost" size="sm" icon={ArrowLeft} onClick={onBack} className="-ml-2.5">{t('hf.detail.back')}</Button></div>}
                <HubPending hf={hf} />
              </>
            )}
    </div>
  );
}
