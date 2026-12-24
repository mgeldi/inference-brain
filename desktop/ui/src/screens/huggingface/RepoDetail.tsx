// One repository, before anything is downloaded: its licence in words, the quants it publishes
// with their sizes, the one the library chose for this PC and why, and the single action. The
// order is the order of a decision: what it is, what you agree to, which file, then the button; the
// button says what it will cost (the size) and, when it is off, why (no licence recorded, no
// checksum published, no engine to add it to). A gated repository says what it needs.
import { ArrowLeft, FileText, TriangleAlert } from 'lucide-react';

import type { HubFile, RepoHit } from '../../api/huggingface';
import { useAppState } from '../../app/AppContext';
import { OptionCard, OptionGroup } from '../../components/domain/OptionCard';
import { ReasonBlock } from '../../components/domain/ReasonBlock';
import { Button } from '../../components/ui/Button';
import { Field, FieldMessage } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { Select } from '../../components/ui/Select';
import { Tag } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { runtimeChoice } from '../models/addModel';
import { BLOCK_KEY, fileBlock, isModelFolder, isOnThisPc, modelFiles, quantOf, readsImages, setAside } from './model';
import { FolderPage } from './FolderPage';
import { OfferButton, OfferSummary } from './Offer';
import { TokenField } from './TokenField';
import { useFocusOnMount } from './useFocusOnMount';
import type { EnginePick, HuggingFace, Target } from './useHuggingFace';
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
  const gpu = useAppState((state) => state.dashboard?.gpu ?? null);
  const cards = useAppState((state) => state.product?.catalog.models);
  const here = (file: HubFile): boolean => isOnThisPc(cards ?? [], repo.repo, file);
  if (files.length === 0) {
    return (
      <section aria-labelledby="hf-files" className="grid gap-2">
        <SectionTitle id="hf-files">{t('hf.files.title')}</SectionTitle>
        <p className="m-0 text-fg-2">{t('hf.files.none')}</p>
      </section>
    );
  }
  const first = files.find((file) => file.path === chosenByFit);
  const others = files.filter((file) => file.path !== chosenByFit);
  const fit = repo.fit;
  const budget = fit?.budget ?? null;
  const reserve = fit?.reserve_bytes ?? null;
  const capacity = budget === null || reserve === null ? null : t('hf.reason.capacity', {
    device: budget.gpu ?? t('hf.reason.systemMemory'),
    total: bytesText(budget.bytes, i18n),
    reserve: bytesText(reserve, i18n),
  });
  const free = gpu?.available === true && gpu.name === budget?.gpu && gpu.memory_free_mib !== null
    ? gpu.memory_free_mib * 1024 ** 2
    : null;
  const liveLimit = free === null || reserve === null ? null : Math.max(0, free - reserve);
  const smaller = liveLimit === null || first === undefined || first.bytes <= liveLimit
    ? undefined
    : [...others].reverse().find((file) => file.bytes <= liveLimit && fileBlock(file) === null);
  return (
    <section aria-labelledby="hf-files" className="grid gap-2.5">
      <SectionTitle id="hf-files">{t('hf.files.title')}</SectionTitle>
      <OptionGroup label={t('hf.files.label')} value={hf.chosen ?? ''} onValueChange={hf.choose}>
        {first === undefined ? null : <FileOption file={first} tag={t('hf.files.chosen')} here={here(first)} />}
        {fit === null ? null : (
          <ReasonBlock className="px-1 pb-1" title={first === undefined ? t('hf.reason.none') : t('hf.reason.title')}>
            {capacity ?? t(first === undefined ? 'hf.reason.noFit' : 'hf.reason.estimated')}
            {capacity === null || first !== undefined ? null : <span className="block">{t('hf.reason.noFit')}</span>}
            {free === null ? null : <span className="block">{t('hf.reason.free', { size: bytesText(free, i18n) })}</span>}
          </ReasonBlock>
        )}
        {others.map((file) => (
          <FileOption key={file.path} file={file} tag={file === smaller ? t('hf.files.fitsNow') : null} here={here(file)} />
        ))}
      </OptionGroup>
      {aside === 0 ? null : <p className="m-0 text-xs text-fg-3">{tn('hf.files.aside', aside)}</p>}
    </section>
  );
}

function FileOption({ file, tag, here }: { readonly file: HubFile; readonly tag: string | null; readonly here: boolean }) {
  const i18n = useI18n();
  const { dynamic, t, tn } = i18n;
  const block = fileBlock(file);
  // A split model is one choice of all its parts: the size is their sum, and the count is said.
  const size = bytesText(file.bytes, i18n);
  return (
    <OptionCard
      value={file.path}
      title={quantOf(file)}
      aside={<span className="tabular-nums">{file.parts.length > 1 ? tn('hf.files.parts', file.parts.length, { size }) : size}</span>}
      description={<span className="block min-w-0 truncate font-mono text-code text-fg-3" title={file.path}>{file.path}</span>}
      tags={
        tag === null && !here ? undefined : (
          <>
            {tag === null ? null : <Tag>{tag}</Tag>}
            {here ? <Tag>{t('hf.files.here')}</Tag> : null}
          </>
        )
      }
      {...(block === null ? {} : { whyNot: dynamic(BLOCK_KEY[block]) })}
    />
  );
}

/** Which installed engine the chosen file is added to, where several read it. */
function EngineChoice({ pick }: { readonly pick: EnginePick }) {
  const { t } = useI18n();
  return (
    <Field label={t('models.addSheet.engine')}>
      {(control) => (
        <Select
          id={control.id}
          label={t('models.addSheet.engine')}
          value={pick.value}
          onValueChange={pick.pick}
          entries={pick.readers.map((runtime) => ({ value: runtime.id, label: runtimeChoice(runtime) }))}
          className="w-full"
        />
      )}
    </Field>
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
  readonly catalogTarget?: Target | null;
  readonly repo: RepoHit;
  readonly hf: HuggingFace;
  /** Where the download button goes: under the files (the wizard), or somewhere else (the sheet's footer). */
  readonly offer: 'inline' | 'elsewhere';
}

export function RepoDetail({ repo, hf, offer, catalogTarget = null }: RepoDetailProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const heading = useFocusOnMount<HTMLHeadingElement>();
  // The shell refused the press. A folder's page shows it with its button, which stays in view; a file's below its list.
  const fixedFile = catalogTarget === null ? null : modelFiles(repo).find((file) => file.path === catalogTarget.file);
  const notStarted =
    hf.startWords === null ? null : (
      <div role="alert">
        <FieldMessage tone="error">{hf.startWords === '' ? t('hf.download.notStartedNone') : t('hf.download.notStarted', { words: hf.startWords })}</FieldMessage>
      </div>
    );
  return (
    <div className="grid gap-5">
      {catalogTarget === null && <div>
        <Button variant="ghost" size="sm" icon={ArrowLeft} onClick={hf.closeRepo} className="-ml-2.5">
          {t('hf.detail.back')}
        </Button>
      </div>}
      <header className="grid gap-1">
        <h3 ref={heading} tabIndex={-1} className="m-0 text-lg font-semibold outline-none [overflow-wrap:anywhere]">
          {nameOf(repo)}
        </h3>
        <span className="font-mono text-code text-fg-3 [overflow-wrap:anywhere]">{repo.repo}</span>
        <span className="text-xs text-fg-3 tabular-nums">{popularity(repo, i18n)}</span>
        {readsImages(repo) ? <Tag className="mt-1 justify-self-start">{t('models.tag.vision')}</Tag> : null}
      </header>
      <Licence repo={repo} />
      {repo.gated ? <Gated hf={hf} /> : null}
      {isModelFolder(repo) ? <FolderPage repo={repo} hf={hf} pinned={offer === 'elsewhere'} notice={notStarted} /> : catalogTarget === null ? <Files repo={repo} hf={hf} /> : (
        <section className="grid gap-1">
          <SectionTitle id="hf-files">{t('hf.files.title')}</SectionTitle>
          <p className="m-0 break-all font-mono text-code">{fixedFile ? fixedFile.path : t('hf.catalogUnavailable', { file: catalogTarget.file })}</p>
          {fixedFile && <span className="text-xs text-fg-2">{bytesText(fixedFile.bytes, i18n)}</span>}
        </section>
      )}
      {catalogTarget !== null || hf.enginePick == null ? null : <EngineChoice pick={hf.enginePick} />}
      {isModelFolder(repo) ? null : notStarted}
      {offer === 'inline' && !isModelFolder(repo) ? (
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
