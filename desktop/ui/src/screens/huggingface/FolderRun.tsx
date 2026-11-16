// The setup of a model folder in view: the one-button setup's chain (the engine, the model with the
// bytes of the whole folder, the start) as its own progress card, the one way to stop it, and how it
// ended. The card is the setup's (`SetupProgressCard` of the wizard, worded by `rowsOf`): the panel adds no
// progress of its own. Before the chain begins the job has no progress yet, and the plan line says what
// the shell does then (it reads the folder's file list and refuses what it cannot check, with nothing
// written). A refusal of that plan is worded here in the window's language; a part that failed is worded
// by its row. The end is the one a single file has: "added to your models", with the way on from it.
import { X } from 'lucide-react';

import type { JobSnapshot } from '../../api';
import type { SetupProgress } from '../../api/pairs';
import { useAppState } from '../../app/AppContext';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { engineLabel } from '../engines/words';
import { SetupProgressCard } from '../wizard/SetupProgress';
import { afterSuccess, rowsOf, transferKeyOf } from '../wizard/setupJob';
import { useTransfer } from '../wizard/useTransfer';
import { CANCELLED_BODY_KEY, cancelPhaseOf, folderAdded, folderRefusalOf } from './folder';
import { isRunning, jobWords } from './model';
import { Head } from './RunHead';
import type { HuggingFace, Run } from './useHuggingFace';
import { folderRefusalWords, nameOfRepo } from './words';

interface FolderRunProps {
  readonly hf: HuggingFace;
  readonly run: Run;
  /** The engine that runs the folder: the name of the first row. */
  readonly engine: string;
  /** Closes what holds the panel; offered once the model is added. */
  readonly onDone?: () => void;
}

/** What the card of a chain is drawn from: its job and progress, the engine's name and the jobs of the snapshot (the install it ran is one). */
interface Chain {
  readonly job: JobSnapshot;
  readonly setup: SetupProgress;
  readonly engine: string;
  readonly jobs: readonly JobSnapshot[];
}

/** The chain's three rows as the setup words them, with the rate of the download that runs (`useTransfer`). */
function ChainCard({ job, setup, engine, jobs }: Chain) {
  const i18n = useI18n();
  const transfer = useTransfer(transferKeyOf(job, setup), job.downloaded_bytes, job.total_bytes);
  return <SetupProgressCard rows={rowsOf(i18n, { job, setup, engine: engineLabel(i18n, engine), transfer, jobs })} />;
}

function CancelButton({ hf, run }: { readonly hf: HuggingFace; readonly run: Run }) {
  const { t } = useI18n();
  return (
    <Button icon={X} busy={run.cancelling} disabled={run.cancelling} onClick={hf.cancelRun}>
      {run.cancelling ? t('hf.run.cancelling') : t('hf.run.cancel')}
    </Button>
  );
}

/** The moments before the chain has a progress: the shell reads the folder's file list. */
function Planning({ hf, run }: { readonly hf: HuggingFace; readonly run: Run }) {
  const { t } = useI18n();
  return (
    <div className="grid gap-3" aria-busy="true">
      <p role="status" className="m-0 flex items-center gap-2.5 text-fg-2">
        <StateGlyph name="loading" />
        {t('hf.folder.plan')}
      </p>
      <div>
        <CancelButton hf={hf} run={run} />
      </div>
    </div>
  );
}

function Running({ hf, run, job, setup, engine, jobs }: Chain & { readonly hf: HuggingFace; readonly run: Run }) {
  const { t } = useI18n();
  return (
    <div className="grid gap-3.5">
      <p className="m-0 max-w-[64ch] text-xs leading-[18px] text-fg-3">{t('wizard.recommend.progress.lead')}</p>
      <ChainCard job={job} setup={setup} engine={engine} jobs={jobs} />
      {setup.model.state === 'running' ? <p className="m-0 text-xs leading-[18px] text-fg-3">{t('hf.folder.run.cancelNote')}</p> : null}
      <div>
        <CancelButton hf={hf} run={run} />
      </div>
    </div>
  );
}

/** A refusal of the plan, or a failure the chain's rows do not word, in the window's language with the job's own words under it. */
function Refused({ job, hf, engine }: { readonly job: JobSnapshot; readonly hf: HuggingFace; readonly engine: string }) {
  const i18n = useI18n();
  const { t } = i18n;
  const refusal = folderRefusalOf(job);
  const words = jobWords(job);
  return (
    <div className="grid gap-3">
      <div role="alert" className="grid gap-1.5">
        <p className="m-0 flex items-center gap-2 font-medium">
          <StateGlyph name="failed" />
          {t('hf.folder.refused.title')}
        </p>
        {refusal === null ? null : <p className="m-0 max-w-[64ch] text-fg-2">{folderRefusalWords(refusal, i18n, engineLabel(i18n, engine))}</p>}
        {words === '' || refusal !== null ? null : (
          <p className="m-0 max-w-[64ch] text-xs leading-[18px] text-fg-3 [overflow-wrap:anywhere]">{t('hf.end.words', { words })}</p>
        )}
      </div>
      <div>
        <Button onClick={hf.leaveRun}>{t('hf.end.back')}</Button>
      </div>
    </div>
  );
}

/**
 * A part failed or the chain was cancelled: what is done stays done; the card says which part stopped. What a
 * cancel deleted is said by where the setup stood (`cancelPhaseOf`): only a file in transfer is deleted. A
 * failure after the row was added (the start) is no "not set up": the model is in the list.
 */
function Stopped({ hf, job, setup, engine, jobs }: Omit<Chain, 'setup'> & { readonly hf: HuggingFace; readonly setup: SetupProgress | null }) {
  const i18n = useI18n();
  const { t } = i18n;
  const cancelled = job.status === 'cancelled';
  const phase = cancelPhaseOf(job);
  let title = t('hf.folder.refused.title');
  if (cancelled) title = phase === 'download' ? t('hf.end.cancelled.title') : t('hf.folder.cancelled.title');
  else if (folderAdded(job)) title = t('hf.folder.notStarted.title');
  return (
    <div className="grid gap-3.5">
      <div role="alert" className="grid gap-1.5">
        <p className="m-0 flex items-center gap-2 font-medium">
          <StateGlyph name={cancelled ? 'stopped' : 'failed'} />
          {title}
        </p>
        {cancelled ? <p className="m-0 max-w-[64ch] text-fg-2">{i18n.dynamic(CANCELLED_BODY_KEY[phase])}</p> : null}
      </div>
      {setup === null ? null : <ChainCard job={job} setup={setup} engine={engine} jobs={jobs} />}
      <div>
        <Button onClick={hf.leaveRun}>{t('hf.end.back')}</Button>
      </div>
    </div>
  );
}

function Done({ hf, run, job, setup, engine, jobs, onDone }: Chain & { readonly hf: HuggingFace; readonly run: Run; readonly onDone: (() => void) | undefined }) {
  const { t } = useI18n();
  const { add } = run;
  const parked = afterSuccess(setup).step === 'stay' && setup.model_key !== null;
  return (
    <div className="grid gap-4">
      <p className="m-0 flex items-center gap-2 font-medium">
        <StateGlyph name="ready" />
        {t('wizard.recommend.done.title', { model: add.phase === 'added' ? add.name : setup.label })}
      </p>
      <ChainCard job={job} setup={setup} engine={engine} jobs={jobs} />
      {add.phase === 'added' ? (
        <div role="status" className="grid gap-1.5 text-fg-2">
          <p className="m-0">{t('hf.add.done', { name: add.name })}</p>
          {parked ? <p className="m-0">{t('wizard.recommend.done.anotherModel')}</p> : null}
        </div>
      ) : null}
      <div className="flex flex-wrap items-center gap-2.5">
        {onDone === undefined || add.phase !== 'added' ? null : (
          <Button variant="primary" onClick={onDone}>
            {t('hf.done.close')}
          </Button>
        )}
        <Button variant="ghost" onClick={hf.leaveRun}>
          {t('hf.done.another')}
        </Button>
      </div>
    </div>
  );
}

/** The setup of a model folder in view, from the job the shell answered with. */
export function FolderRunView({ hf, run, engine, jobs, onDone }: FolderRunProps & { readonly jobs: readonly JobSnapshot[] }) {
  const { t } = useI18n();
  const { job } = hf;
  const setup = job?.setup ?? null;
  let view;
  if (job === null || (isRunning(job) && setup === null)) view = <Planning hf={hf} run={run} />;
  else if (isRunning(job) && setup !== null) view = <Running hf={hf} run={run} job={job} setup={setup} engine={engine} jobs={jobs} />;
  else if (job.status === 'succeeded') {
    view = setup === null ? <p className="m-0 text-fg-2">{t('hf.run.unreadable')}</p> : <Done hf={hf} run={run} job={job} setup={setup} engine={engine} jobs={jobs} onDone={onDone} />;
  } else if (job.status === 'cancelled' || (setup !== null && folderRefusalOf(job) === null)) view = <Stopped hf={hf} job={job} setup={setup} engine={engine} jobs={jobs} />;
  else view = <Refused job={job} hf={hf} engine={engine} />;
  return (
    <div className="grid gap-5">
      <Head title={nameOfRepo(run.repo)} repo={run.repo} />
      {view}
    </div>
  );
}

/** The view, with the jobs of the snapshot. */
export function FolderRun(props: FolderRunProps) {
  const jobs = useAppState((state) => state.product?.jobs);
  return <FolderRunView {...props} jobs={jobs ?? NO_JOBS} />;
}

const NO_JOBS: readonly JobSnapshot[] = [];
