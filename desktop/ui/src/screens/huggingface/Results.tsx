// What a search found: the repositories in the hub's own order, each with its licence, how many
// people take it, the quant chosen for this PC with its size, and a fit bar at the one scale every
// bar of the app shares (a mark at the card's size). A repository that would not answer stays in
// the list with the hub's words, and a search with no hits says so. A row is one button over its
// whole width: it opens the repository.
import { TriangleAlert } from 'lucide-react';
import { useEffect, useRef } from 'react';

import type { HubFile, RepoHit } from '../../api/huggingface';
import { FitBar } from '../../components/domain/FitBar';
import { FitLabel } from '../../components/state/FitLabel';
import { Icon } from '../../components/ui/Icon';
import { InlineEmpty } from '../../components/ui/EmptyState';
import { Tag } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import { MIDDLE_DOT } from '../../lib/symbols';
import { Legend } from '../models/Legend';
import { SCALE } from '../models/words';
import { quantOf, readsImages, repoFit, showsBar } from './model';
import { fitBarLabel, fitVerdict, folderSize, folderTag, nameOf, ownerOf, popularity, quantSize, sizeAfterQuant } from './words';

/** The name as the one button of a row: its hit area is the whole row, and the focus ring draws round it. */
export const OPEN_BUTTON =
  "block max-w-full truncate text-left after:absolute after:inset-0 after:content-[''] focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-iris";

interface RowProps {
  readonly repo: RepoHit;
  /** This is the row the person came back from: it takes the focus once, as the list is drawn. */
  readonly focusMe: boolean;
  readonly gpuGb: number | null;
  readonly ramGb: number | null;
  readonly markGb: number;
  /** Why no engine that reads it runs on this PC; it takes the place of the fit. */
  readonly blocked: string | null;
  readonly onOpen: (repo: RepoHit) => void;
}

/** The licence, cut with an ellipsis when it is long (`other: edge0-community-model-1.0`); the tip says all of it. */
function LicenceTag({ licence }: { readonly licence: string | null }) {
  const { t } = useI18n();
  return licence === null ? (
    <Tag missing>{t('hf.licence.none')}</Tag>
  ) : (
    <Tag title={t('hf.licence.tipNamed', { licence })} className="max-w-[20ch]">
      <span className="min-w-0 truncate">{licence}</span>
    </Tag>
  );
}

/**
 * What a result says of its size, at the end of the verdict's line: for a model folder the whole
 * folder's; else the chosen quant and its size. A long quant name (a file that states none is named
 * by its file name) gives way with an ellipsis; the size after it never does.
 */
function SizeText({ repo, file }: { readonly repo: RepoHit; readonly file: HubFile | null }) {
  const i18n = useI18n();
  const { model_folder: folder } = repo;
  if (folder !== null) {
    const text = folderSize(folder, i18n);
    return (
      <span className="ml-auto min-w-0 truncate whitespace-nowrap text-fg-2" title={text}>
        {text}
      </span>
    );
  }
  if (file === null) return null;
  return (
    <span className="ml-auto flex min-w-0 items-baseline text-fg-2" title={quantSize(file, i18n)}>
      <span className="min-w-0 truncate">{quantOf(file)}</span>
      <span className="flex-none whitespace-pre">{sizeAfterQuant(file, i18n)}</span>
    </span>
  );
}

function ResultRow({ repo, focusMe, gpuGb, ramGb, markGb, blocked, onOpen }: RowProps) {
  const i18n = useI18n();
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (focusMe) button.current?.focus();
    // Once, when the list is drawn: a later change of the row must not take the focus again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const { t } = i18n;
  const fit = repoFit(repo, gpuGb, ramGb);
  const verdict = fitVerdict(fit, i18n);
  return (
    <li className="relative grid min-w-0 gap-1.5 px-4 py-3 transition-colors duration-(--ib-duration-fast) hover:bg-hover">
      <div className="flex min-w-0 items-center gap-2">
        <h3 className="m-0 min-w-0 flex-1 truncate text-md leading-5 font-medium" title={repo.repo}>
          <button
            ref={button}
            type="button"
            data-ib-row=""
            className={cn(OPEN_BUTTON, blocked !== null && 'text-fg-3')}
            onClick={() => {
              onOpen(repo);
            }}
          >
            {nameOf(repo)}
          </button>
        </h3>
        <div className="relative z-1 flex flex-none items-center gap-1.5">
          {repo.model_folder === null ? null : <Tag>{folderTag(repo.model_folder, i18n)}</Tag>}
          {readsImages(repo) ? <Tag>{t('models.tag.vision')}</Tag> : null}
          {repo.gated ? <Tag title={t('hf.gated.tip')}>{t('hf.gated.tag')}</Tag> : null}
          <LicenceTag licence={repo.licence} />
        </div>
      </div>
      <p className="m-0 flex min-w-0 items-baseline gap-1.5 text-xs text-fg-3">
        <span className="min-w-0 truncate font-mono text-code" title={repo.repo}>
          {ownerOf(repo)}
        </span>
        <span aria-hidden="true">{MIDDLE_DOT}</span>
        <span className="flex-none whitespace-nowrap tabular-nums">{popularity(repo, i18n)}</span>
      </p>
      {blocked === null && showsBar(fit) ? <FitBar gpuGb={fit.gpuGb} ramGb={fit.ramGb} doesNotFit={fit.doesNotFit} markGb={markGb} label={fitBarLabel(fit, i18n)} /> : null}
      <div className="flex min-w-0 items-center gap-2 tabular-nums">
        {blocked === null ? <FitLabel tone={verdict.tone} label={verdict.label} detail={verdict.detail} className="flex-none" /> : <FitLabel tone="idle" label={blocked} />}
        <SizeText repo={repo} file={fit.file} />
      </div>
      {repo.note === null ? null : (
        <p className="m-0 flex items-start gap-1.5 text-xs leading-[18px] text-fg-3">
          <Icon icon={TriangleAlert} size={14} className="mt-0.5 text-warn" />
          <span className="min-w-0 [overflow-wrap:anywhere]">{t('hf.row.note', { words: repo.note })}</span>
        </p>
      )}
    </li>
  );
}

interface ResultsProps {
  readonly query: string;
  readonly returnTo: string | null;
  readonly repos: readonly RepoHit[];
  readonly gpuGb: number | null;
  /** The system memory in GB, which a launch that keeps part of the weights there adds to the card. */
  readonly ramGb?: number | null;
  readonly markGb: number;
  /** Why no engine that reads a repository runs on this PC, in words. */
  readonly blockedOf?: (repo: RepoHit) => string | null;
  readonly onOpen: (repo: RepoHit) => void;
  readonly className?: string;
}

export function Results({ query, returnTo, repos, gpuGb, ramGb = null, markGb, blockedOf = () => null, onOpen, className }: ResultsProps) {
  const { t, tn, format } = useI18n();
  if (repos.length === 0) {
    return (
      <InlineEmpty className={cn('min-h-[120px] content-center gap-1', className)}>
        <span className="block">{t('hf.none.title', { query })}</span>
        <span className="mt-1 block text-xs">{t('hf.none.body')}</span>
      </InlineEmpty>
    );
  }
  return (
    <section aria-label={t('hf.results.label')} className={cn('grid gap-2.5', className)}>
      <p role="status" className="m-0 text-xs text-fg-3">
        {tn('hf.results.count', repos.length, { query })}
      </p>
      <ul className="m-0 grid list-none divide-y divide-line overflow-hidden rounded-xl border border-line bg-surface p-0 shadow-hi">
        {repos.map((repo) => (
          <ResultRow key={repo.repo} repo={repo} focusMe={repo.repo === returnTo} gpuGb={gpuGb} ramGb={ramGb} markGb={markGb} blocked={blockedOf(repo)} onOpen={onOpen} />
        ))}
      </ul>
      <Legend markGb={markGb} scale={t('hf.legend.scale', { max: format.number(SCALE.max) })} />
    </section>
  );
}
