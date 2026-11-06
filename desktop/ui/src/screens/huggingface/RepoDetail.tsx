// One repository, before anything is downloaded: its licence in words, the quants it publishes
// with their sizes, the one the library chose for this PC and why, and the single action. The
// order is the order of a decision: what it is, what you agree to, which file, then the button; the
// button says what it will cost (the size) and, when it is off, why (no licence recorded, no
// checksum published, no engine to add it to). A gated repository says what it needs.
import { ArrowLeft, FileText, TriangleAlert } from 'lucide-react';

import type { HubFile, RepoHit } from '../../api/huggingface';
import { OptionCard, OptionGroup } from '../../components/domain/OptionCard';
import { ReasonBlock } from '../../components/domain/ReasonBlock';
import { Button } from '../../components/ui/Button';
import { FieldMessage } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { Tag } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { BLOCK_KEY, fileBlock, modelFiles, quantOf, setAside } from './model';
import { OfferButton, OfferSummary } from './Offer';
import { TokenField } from './TokenField';
import { useFocusOnMount } from './useFocusOnMount';
import type { HuggingFace } from './useHuggingFace';
import { bytesText, nameOf, popularity } from './words';

function SectionTitle({ children, id }: { readonly children: string; readonly id?: string }) {
  return (
    <h4 id={id} className="m-0 text-sm font-semibold">
      {children}
    </h4>
  );
}

/** The licence, in the author's own word, before anything is downloaded. */
function Licence({ repo }: { readonly repo: RepoHit }) {
  const { t } = useI18n();
  const { licence } = repo;
  return (
    <section aria-labelledby="hf-licence" className="grid gap-1.5">
      <SectionTitle id="hf-licence">{t('hf.licence.title')}</SectionTitle>
      {licence === null ? (
        <p className="m-0 flex items-start gap-2 text-fg-2">
          <Icon icon={TriangleAlert} className="mt-0.5 text-warn" />
          <span>{t('hf.licence.missing')}</span>
        </p>
      ) : (
        <>
          <p className="m-0 flex items-center gap-2">
            <Icon icon={FileText} className="text-fg-2" />
            <b className="font-medium [overflow-wrap:anywhere]">{licence}</b>
          </p>
          <p className="m-0 max-w-[64ch] text-xs leading-[18px] text-fg-3">{t('hf.licence.body')}</p>
        </>
      )}
    </section>
  );
}

function Files({ repo, hf }: { readonly repo: RepoHit; readonly hf: HuggingFace }) {
  const i18n = useI18n();
  const { t, tn } = i18n;
  const files = modelFiles(repo);
  const chosenByFit = repo.fit?.chosen?.path ?? null;
  const aside = setAside(repo);
  if (files.length === 0) {
    return (
      <section aria-labelledby="hf-files" className="grid gap-2">
        <SectionTitle id="hf-files">{t('hf.files.title')}</SectionTitle>
        <p className="m-0 text-fg-2">{t('hf.files.none')}</p>
      </section>
    );
  }
  // The version chosen for this PC comes first, with the library's reason under it; the others
  // follow by size, as the library lists them.
  const first = files.find((file) => file.path === chosenByFit);
  const others = files.filter((file) => file.path !== chosenByFit);
  const reason =
    repo.fit === null || repo.fit.reason === '' ? null : (
      <ReasonBlock className="px-1 pb-1" title={first === undefined ? t('hf.reason.none') : t('hf.reason.title')}>
        {repo.fit.reason}
      </ReasonBlock>
    );
  return (
    <section aria-labelledby="hf-files" className="grid gap-2.5">
      <SectionTitle id="hf-files">{t('hf.files.title')}</SectionTitle>
      <OptionGroup label={t('hf.files.label')} value={hf.chosen ?? ''} onValueChange={hf.choose}>
        {first === undefined ? reason : null}
        {first === undefined ? null : <FileOption file={first} byFit />}
        {first === undefined ? null : reason}
        {others.map((file) => (
          <FileOption key={file.path} file={file} byFit={false} />
        ))}
      </OptionGroup>
      {aside === 0 ? null : <p className="m-0 text-xs text-fg-3">{tn('hf.files.aside', aside)}</p>}
    </section>
  );
}

function FileOption({ file, byFit }: { readonly file: HubFile; readonly byFit: boolean }) {
  const i18n = useI18n();
  const { t, dynamic } = i18n;
  const block = fileBlock(file);
  return (
    <OptionCard
      value={file.path}
      title={quantOf(file)}
      aside={<span className="tabular-nums">{bytesText(file.bytes, i18n)}</span>}
      description={<span className="block min-w-0 truncate font-mono text-code text-fg-3" title={file.path}>{file.path}</span>}
      tags={byFit ? <Tag>{t('hf.files.chosen')}</Tag> : undefined}
      {...(block === null ? {} : { whyNot: dynamic(BLOCK_KEY[block]) })}
    />
  );
}

function Gated({ hf }: { readonly hf: HuggingFace }) {
  const { t } = useI18n();
  return (
    <section aria-label={t('hf.gated.tag')} className="grid gap-2.5">
      <FieldMessage tone="warn">{t('hf.gated.body')}</FieldMessage>
      <TokenField token={hf.token} note={null} />
    </section>
  );
}

interface RepoDetailProps {
  readonly repo: RepoHit;
  readonly hf: HuggingFace;
  /** Where the download button goes: under the files (the wizard), or somewhere else (the sheet's footer). */
  readonly offer: 'inline' | 'elsewhere';
}

export function RepoDetail({ repo, hf, offer }: RepoDetailProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <div className="grid gap-5">
      <div>
        <Button variant="ghost" size="sm" icon={ArrowLeft} onClick={hf.closeRepo} className="-ml-2.5">
          {t('hf.detail.back')}
        </Button>
      </div>
      <header className="grid gap-1">
        <h3 ref={heading} tabIndex={-1} className="m-0 text-lg font-semibold outline-none [overflow-wrap:anywhere]">
          {nameOf(repo)}
        </h3>
        <span className="font-mono text-code text-fg-3 [overflow-wrap:anywhere]">{repo.repo}</span>
        <span className="text-xs text-fg-3 tabular-nums">{popularity(repo, i18n)}</span>
      </header>
      <Licence repo={repo} />
      {repo.gated ? <Gated hf={hf} /> : null}
      <Files repo={repo} hf={hf} />
      {hf.startWords === null ? null : (
        <div role="alert">
          <FieldMessage tone="error">{hf.startWords === '' ? t('hf.download.notStartedNone') : t('hf.download.notStarted', { words: hf.startWords })}</FieldMessage>
        </div>
      )}
      {offer === 'inline' ? (
        <div className="grid gap-2.5 border-t border-line pt-4">
          <OfferSummary hf={hf} id="hf-offer" />
          <div className="flex flex-wrap items-center gap-2.5">
            <OfferButton hf={hf} describedBy="hf-offer" variant="secondary" />
          </div>
        </div>
      ) : null}
    </div>
  );
}
