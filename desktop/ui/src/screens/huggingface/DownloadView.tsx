// A download in view: where the file is coming from, how far it is, the one way to stop it, and
// how it ended in words. It follows the job the library reports: the percent and the amount while
// bytes arrive, then "checking" (the file is read once and compared with the SHA-256 the hub
// publishes) and "writing". The end is one of a few plain statements: verified and added, verified
// and not added, cancelled (the partial is deleted), failed the check (the file is deleted and
// nothing is in the models folder), or stopped (with the library's words). A running download is
// never hidden: closing the panel does not stop it, and opening it again finds it.
import { CircleAlert, X } from 'lucide-react';
import { Link, useNavigate } from 'react-router';

import { useAppState } from '../../app/AppContext';
import { ENGINES, modelPath } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { Progress } from '../../components/ui/Progress';
import { StateGlyph } from '../../components/state/StateGlyph';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { engineLabel } from '../engines/words';
import { FolderRun } from './FolderRun';
import { cardOfFile, endingOf, fileHere, isRunning, jobWords, percentOf, stageOf, type Ending } from './model';
import { Head } from './RunHead';
import type { HuggingFace, Run } from './useHuggingFace';
import { bytesText, shortDigest } from './words';
import type { DownloadResult } from '../../api/huggingface';
import type { JobSnapshot } from '../../api';
import type { MessageKey } from '../../i18n';

const TITLE: Readonly<Record<Ending, MessageKey>> = {
  cancelled: 'hf.end.cancelled.title',
  checksum: 'hf.end.checksum.title',
  placing: 'hf.end.placing.title',
  transfer: 'hf.end.transfer.title',
  refused: 'hf.end.refused.title',
  here: 'hf.end.here.title',
};

const BODY: Readonly<Record<Ending, MessageKey>> = {
  cancelled: 'hf.end.cancelled.body',
  checksum: 'hf.end.checksum.body',
  placing: 'hf.end.placing.body',
  transfer: 'hf.end.transfer.body',
  refused: 'hf.end.refused.body',
  here: 'hf.end.here.body',
};

/** What became of the picture reader beside the row the download added. */
const VISION_WORDS: Readonly<Record<NonNullable<DownloadResult['vision']>, MessageKey>> = {
  on: 'hf.done.visionOn',
  off: 'hf.done.visionOff',
  failed: 'hf.done.visionFailed',
};

function Running({ run, job, onCancel }: { readonly run: Run; readonly job: JobSnapshot; readonly onCancel: () => void }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const stage = stageOf(job);
  const percent = percentOf(job);
  const total = job.total_bytes;
  const amount =
    total === null
      ? bytesText(job.downloaded_bytes, i18n)
      : t('hf.run.amount', { done: bytesText(job.downloaded_bytes, i18n), total: bytesText(total, i18n) });
  const checking = stage === 'verifying' || stage === 'publishing';
  return (
    <div className="grid gap-3" aria-busy="true">
      <div className="flex items-center gap-2.5">
        <StateGlyph name={checking ? 'loading' : 'dl'} {...(percent === null ? {} : { progress: percent })} />
        <b role="status" className="font-medium">
          {t(`hf.run.stage.${stage}`)}
        </b>
      </div>
      <Progress value={checking ? 100 : (percent ?? 0)} label={t('hf.run.label')} />
      <div className="flex min-w-0 items-center gap-2 text-xs text-fg-2 tabular-nums">
        <span className="min-w-0 truncate">
          {percent === null || checking ? null : <b className="font-medium text-fg">{format.percent(percent / 100)}</b>}
          {percent === null || checking ? null : SPACE + MIDDLE_DOT + SPACE}
          {checking && job.downloaded_bytes === 0 ? null : amount}
        </span>
      </div>
      <p className="m-0 text-xs leading-[18px] text-fg-3">{t(`hf.run.hint.${stage}`)}</p>
      <div className="flex items-center gap-2.5">
        <Button icon={X} busy={run.cancelling} disabled={run.cancelling} onClick={onCancel}>
          {run.cancelling ? t('hf.run.cancelling') : t('hf.run.cancel')}
        </Button>
      </div>
    </div>
  );
}

function Verified({ result }: { readonly result: DownloadResult }) {
  const i18n = useI18n();
  const { t } = i18n;
  return (
    <div className="grid gap-1.5">
      <p className="m-0 flex items-center gap-2 font-medium">
        <StateGlyph name="ready" />
        {t('hf.done.title')}
      </p>
      <p className="m-0 max-w-[64ch] text-fg-2">
        {t('hf.done.checked', { digest: shortDigest(result.sha256), size: bytesText(result.bytes, i18n) })}
      </p>
      <p className="m-0 font-mono text-code text-fg-3 [overflow-wrap:anywhere]" title={result.path}>
        {result.path}
      </p>
    </div>
  );
}

/**
 * The ways on for a file whose engine did not take it: every installed engine that reads it, by name.
 * A refusal that is the file's own (`final`) is Strata's, and Strata is not offered again.
 */
export function AddAgain({ addTo, final, onAdd }: { readonly addTo: readonly string[]; readonly final: boolean; readonly onAdd: (backend?: string) => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const engines = addTo.filter((backend) => !final || backend !== 'strata');
  if (engines.length < 2 && !final) return <Button onClick={() => { onAdd(); }}>{t('hf.add.retry')}</Button>;
  return engines.map((backend) => <Button key={backend} onClick={() => { onAdd(backend); }}>{t('hf.add.with', { engine: engineLabel(i18n, backend) })}</Button>);
}

function Added({ run, result, hf, onDone }: { readonly run: Run; readonly result: DownloadResult; readonly hf: HuggingFace; readonly onDone?: () => void }) {
  const { t, dynamic } = useI18n();
  const { add } = run;
  return (
    <div className="grid gap-4">
      <Verified result={result} />
      {add.phase === 'added' ? (
        <div role="status" className="grid gap-1.5 text-fg-2">
          <p className="m-0">{t('hf.add.done', { name: add.name })}</p>
          {result.vision === null ? null : <p className="m-0">{dynamic(VISION_WORDS[result.vision])}</p>}
        </div>
      ) : add.phase === 'failed' ? (
        <div role="alert" className="grid gap-2">
          <p className="m-0 flex items-start gap-1.5 text-bad-fg">
            <CircleAlert className="mt-0.5 size-3.5 flex-none" aria-hidden="true" strokeWidth={1.5} />
            <span>{add.words === '' ? t('hf.add.failedNone') : t('hf.add.failed', { words: add.words })}</span>
          </p>
          <p className="m-0 max-w-[64ch] text-fg-2">
            {t((hf.addTo ?? []).length > 1 ? 'hf.add.other' : 'hf.add.otherMissing')}
            {(hf.addTo ?? []).length > 1 ? null : <Link to={ENGINES.path} className="ml-1.5 rounded-sm font-medium text-fg underline">{t('addModel.openEngines')}</Link>}
          </p>
        </div>
      ) : (
        <p role="status" className="m-0 text-fg-3">
          {t('hf.add.adding')}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2.5">
        {add.phase === 'failed' ? <AddAgain addTo={hf.addTo ?? []} final={add.final === true} onAdd={hf.retryAdd} /> : null}
        {onDone === undefined || add.phase !== 'added' ? null : (
          <Button variant="primary" onClick={onDone}>
            {t('hf.done.close')}
          </Button>
        )}
        {add.phase === 'adding' ? null : (
          <Button variant="ghost" onClick={hf.leaveRun}>
            {t('hf.done.another')}
          </Button>
        )}
      </div>
    </div>
  );
}

/** The card a file already is, with the way to it: the add sheet's words for the same refusal. */
function TakenBy({ card, onDone }: { readonly card: { readonly key: string; readonly name: string }; readonly onDone: (() => void) | undefined }) {
  const { t } = useI18n();
  const navigate = useNavigate();
  return (
    <div className="grid justify-items-start gap-1.5">
      <p role="status" className="m-0 max-w-[64ch] text-fg-2">
        {t('models.addSheet.taken', { model: card.name })}
      </p>
      <Button
        variant="primary"
        onClick={() => {
          onDone?.();
          void navigate(modelPath(card.key));
        }}
      >
        {t('models.addSheet.openCard')}
      </Button>
    </div>
  );
}

/**
 * A download that found its file already in the models folder: it says so and adds the file as it
 * is, or, when the file already is a card, names that card and opens it instead of adding a second.
 */
function AlreadyHere({ path, run, hf, onDone }: { readonly path: string; readonly run: Run; readonly hf: HuggingFace; readonly onDone: (() => void) | undefined }) {
  const { t } = useI18n();
  const { add } = run;
  const models = useAppState((state) => state.product?.catalog.models);
  const known = models === undefined ? null : cardOfFile(models, path);
  const card = add.phase === 'taken' ? add : known === null ? null : { key: known.key, name: known.display_name };
  if (card !== null && add.phase !== 'added') return <TakenBy card={card} onDone={onDone} />;
  return (
    <div className="grid gap-2">
      <p className="m-0 font-mono text-code text-fg-3 [overflow-wrap:anywhere]">{path.split(/[\\/]/).pop() ?? path}</p>
      {add.phase === 'added' ? (
        <p role="status" className="m-0 text-fg-2">
          {t('hf.add.done', { name: add.name })}
        </p>
      ) : add.phase === 'failed' ? (
        <p role="alert" className="m-0 text-bad-fg">
          {add.words === '' ? t('hf.add.failedNone') : t('hf.add.failed', { words: add.words })}
        </p>
      ) : null}
      {add.phase === 'added' ? null : (
        <div className="flex">
          <Button
            variant="primary"
            busy={add.phase === 'adding'}
            disabled={add.phase === 'adding'}
            onClick={() => {
              hf.addExisting(path);
            }}
          >
            {t('hf.end.here.add')}
          </Button>
        </div>
      )}
    </div>
  );
}

function Ended({ job, run, hf, onDone }: { readonly job: JobSnapshot; readonly run: Run; readonly hf: HuggingFace; readonly onDone: (() => void) | undefined }) {
  const { t, dynamic } = useI18n();
  const ending = endingOf(job);
  const words = jobWords(job);
  const here = fileHere(job);
  return (
    <div className="grid gap-3">
      <div role="alert" className="grid gap-1.5">
        <p className="m-0 flex items-center gap-2 font-medium">
          <StateGlyph name={ending === 'cancelled' ? 'stopped' : 'failed'} />
          {dynamic(TITLE[ending])}
        </p>
        <p className="m-0 max-w-[64ch] text-fg-2">{dynamic(BODY[ending])}</p>
        {here === null ? null : <AlreadyHere path={here} run={run} hf={hf} onDone={onDone} />}
        {words === '' || ending === 'cancelled' || ending === 'here' ? null : (
          <p className="m-0 max-w-[64ch] text-xs leading-[18px] text-fg-3 [overflow-wrap:anywhere]">{t('hf.end.words', { words })}</p>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-2.5">
        <Button onClick={hf.leaveRun}>{t('hf.end.back')}</Button>
        <span className="sr-only">{run.file}</span>
      </div>
    </div>
  );
}

export function DownloadView({ hf, onDone }: { readonly hf: HuggingFace; readonly onDone?: () => void }) {
  const { t } = useI18n();
  const { run, job, result } = hf;
  if (run === null) return null;
  // The setup of a model folder is the setup's own chain: its job is a driver with three parts, not one file.
  if (run.folder !== undefined) return <FolderRun hf={hf} run={run} engine={run.folder.engine} {...(onDone === undefined ? {} : { onDone })} />;
  return (
    <div className="grid gap-5">
      <Head title={run.quant ?? run.file} repo={run.repo} />
      {job === null ? (
        <p role="status" className="m-0 text-fg-3" aria-busy="true">
          {t('hf.run.starting')}
        </p>
      ) : isRunning(job) ? (
        <Running run={run} job={job} onCancel={hf.cancelRun} />
      ) : job.status === 'succeeded' && result !== null ? (
        <Added run={run} result={result} hf={hf} {...(onDone === undefined ? {} : { onDone })} />
      ) : job.status === 'succeeded' ? (
        <p className="m-0 text-fg-2">{t('hf.run.unreadable')}</p>
      ) : (
        <Ended job={job} run={run} hf={hf} onDone={onDone} />
      )}
    </div>
  );
}
