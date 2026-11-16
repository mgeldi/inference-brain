// The recommendation step while a setup runs, or after it ended: the progress card of the chain,
// the failure of a part with the way on from it, the end of a cancel, and the end of a setup that did not
// start the model. The chain runs in the shell and its job is read from the product snapshot, so a window
// that was closed and opened again shows it from where it is. A setup that ended well and started the
// model goes straight on to the loading step.
import { useEffect, useRef, useState } from 'react';

import type { JobSnapshot, ProductSnapshot } from '../../api';
import type { SetupProgress } from '../../api/pairs';
import { useApi } from '../../app/AppContext';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { wordsOfRejection } from '../engines/jobs';
import { bytesText } from '../models/words';
import { forgetStarted, startedBy } from '../recipes/interruptedSetup';
import { CancelSetupDialog } from './CancelSetupDialog';
import type { Nav } from './nav';
import { requestOf } from './pairs';
import { SetupProgressCard } from './SetupProgress';
import { afterSuccess, engineNameOf, lowerMemory, pairOfSetup, partialBytes, rowsOf, transferKeyOf, type SetupView } from './setupJob';
import { StepHead, StepShell, type Primary } from './StepShell';
import { useTransfer } from './useTransfer';

type Shown = Exclude<SetupView, { readonly kind: 'choose' }>;

interface Props {
  readonly product: ProductSnapshot;
  readonly nav: Nav;
  readonly view: Shown;
}

/** The views of a setup: running, failed or cancelled, and done. */
export function RecommendSetup({ product, nav, view }: Props) {
  switch (view.kind) {
    case 'running':
      return <Running product={product} nav={nav} view={view} />;
    case 'done':
      return <Finished nav={nav} job={view.job} setup={view.setup} />;
    default:
      // Keyed by the job: a retry that fails before the next snapshot is a new job, so the
      // view's own state (the pending retry) starts fresh instead of keeping both buttons disabled.
      return <Ended key={view.job.id} product={product} nav={nav} view={view} />;
  }
}

function useRows(product: ProductSnapshot, job: JobSnapshot, setup: SetupProgress) {
  const i18n = useI18n();
  // The rate of the download that runs, from the byte counts the snapshots bring.
  const transfer = useTransfer(transferKeyOf(job, setup), job.downloaded_bytes, job.total_bytes);
  return rowsOf(i18n, { job, setup, engine: engineNameOf(i18n, product, setup), transfer, jobs: product.jobs });
}

/** The chain runs: the three parts, a cancel that asks first while the model comes down, and no way back. */
function Running({ product, nav, view }: Props) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const { job, setup } = view;
  const [asking, setAsking] = useState(false);
  const [stopping, setStopping] = useState(false);
  const rows = useRows(product, job, setup);
  const partial = partialBytes(view);
  // A chain this window did not start (it was closed and opened again) is followed to its end all the same.
  const { tracked, track } = nav.setup;
  useEffect(() => {
    if (tracked !== job.id) track(job.id);
  }, [tracked, track, job.id]);
  const stop = (): void => {
    setAsking(false);
    setStopping(true);
    api.cancelJob(job.id).catch(() => {
      setStopping(false);
    });
  };
  const primary: Primary = {
    label: t('wizard.recommend.settingUp'),
    busy: true,
    arrow: false,
    onClick: () => undefined,
    alternative: {
      label: t('wizard.recommend.cancel'),
      onClick: () => {
        if (partial === null) stop();
        else setAsking(true);
      },
      // the start has nothing to cancel: it is asked and the daemon answers
      disabled: stopping || setup.now === 'start',
    },
  };
  // The download and the start are the "Load" step of the list, which the one button reaches without the three by hand.
  return (
    <StepShell step="recommend" marker="load" onGo={nav.go} onBack={nav.back} primary={primary} backDisabled>
      <StepHead title={t('wizard.recommend.progress.title', { model: setup.label })} lead={t('wizard.recommend.progress.lead')} />
      <SetupProgressCard rows={rows} />
      {setup.model.state === 'running' ? <Note className="mt-4">{t('wizard.recommend.cancelNote')}</Note> : null}
      {asking && partial !== null ? (
        <CancelSetupDialog
          size={bytesText(partial, i18n)}
          checking={job.stage === 'verifying'}
          onKeep={() => {
            setAsking(false);
          }}
          onCancel={stop}
        />
      ) : null}
    </StepShell>
  );
}

/** A part failed or the chain was cancelled: what is done stays done, and the way on is a retry or the manual steps. */
function Ended({ product, nav, view }: Props) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const { job, setup } = view;
  const [retrying, setRetrying] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const rows = useRows(product, job, setup);
  const pair = pairOfSetup(product, setup);
  const request = pair === null ? null : requestOf(pair);
  const memory = lowerMemory(setup);
  const manually = (): void => {
    nav.setup.dismiss(job.id);
    nav.go('engine');
  };
  const retry = (): void => {
    if (request === null || api.pairs === undefined) return;
    setRetrying(true);
    setRefusal(null);
    // busy until the snapshot carries the new job and the step shows it (a click in between would be refused)
    api.pairs.setUp(request).then(startedBy(request.id, nav.setup.track), (rejection: unknown) => {
      setRefusal(wordsOfRejection(rejection));
      setRetrying(false);
    });
  };
  const choosing = { label: t('wizard.recommend.chooseManually'), onClick: manually, disabled: retrying };
  let primary: Primary = { label: t('wizard.recommend.chooseManually'), onClick: manually };
  if (memory !== null) {
    primary = {
      label: t('wizard.recommend.lowerMemory'),
      onClick: () => {
        nav.chooseModel(memory);
        nav.setup.dismiss(job.id);
        nav.go('memory');
      },
      alternative: choosing,
    };
  } else if (request !== null && api.pairs !== undefined) {
    primary = { label: t('wizard.recommend.tryAgain'), onClick: retry, busy: retrying, alternative: choosing };
  }
  const title = view.kind === 'cancelled' ? t('wizard.recommend.cancelled.title') : t('wizard.recommend.failed.title', { model: setup.label });
  return (
    <StepShell step="recommend" onGo={nav.go} onBack={nav.back} primary={primary}>
      <StepHead title={title} lead={t(view.kind === 'cancelled' ? 'wizard.recommend.cancelled.lead' : 'wizard.recommend.failed.lead')} />
      <SetupProgressCard rows={rows} />
      {refusal === null || refusal === '' ? null : (
        <p role="alert" className="m-0 mt-4 text-xs text-bad-fg [overflow-wrap:anywhere]">
          {refusal}
        </p>
      )}
    </StepShell>
  );
}

/** One optional step of a setup that failed: the sentence that says what it means, and the tool's own words. */
interface Failure {
  readonly sentence: 'wizard.recommend.done.optionalFailed' | 'wizard.recommend.done.visionFailed';
  readonly words: string;
}

/**
 * The chain ended well. A started model goes straight on to the loading step, and nothing of this view is
 * drawn for the moment before it does; one that was not started (another runs) is said, under a heading
 * that takes the focus like every other view of the step.
 */
function Finished({ nav, job, setup }: { readonly nav: Nav; readonly job: JobSnapshot; readonly setup: SetupProgress }) {
  const { t } = useI18n();
  const after = afterSuccess(setup);
  const went = useRef(false);
  const { chooseModel, go, setup: ledger } = nav;
  // A setup that ended well but whose optional steps failed (the draft layers, the picture reader) says
  // so before it moves on: the model is ready, the extras are not, each in the tool's own words, and the
  // setup can be pressed again. Both are said when both failed.
  const failures: readonly Failure[] = [
    ...(setup.optional_failed === null ? [] : [{ sentence: 'wizard.recommend.done.optionalFailed', words: setup.optional_failed } as const]),
    ...(setup.vision_failed === null ? [] : [{ sentence: 'wizard.recommend.done.visionFailed', words: setup.vision_failed } as const]),
  ];
  const [first] = failures;
  const key = after.step === 'load' && first === undefined ? after.key : null;
  // The setup ended well: its record goes, so no later start of the app calls it interrupted.
  useEffect(() => {
    forgetStarted();
  }, [job.id]);
  useEffect(() => {
    if (key === null || went.current) return;
    went.current = true;
    chooseModel(key);
    ledger.dismiss(job.id);
    go('load');
  }, [key, chooseModel, ledger, go, job.id]);
  return (
    <StepShell
      step="recommend"
      onGo={nav.go}
      onBack={nav.back}
      primary={{
        label: t('wizard.recommend.continue'),
        onClick: () => {
          nav.setup.dismiss(job.id);
          if (after.step === 'load') {
            nav.chooseModel(after.key);
            nav.go('load');
          } else nav.go('done');
        },
      }}
    >
      {first !== undefined ? (
        <>
          <StepHead glyph={<StateGlyph name="ready" size={24} />} title={t('wizard.recommend.done.title', { model: setup.label })} lead={t(first.sentence)} />
          {failures.map((failure, index) => (
            <div key={failure.sentence} className={index === 0 ? undefined : 'mt-5 grid gap-2.5'}>
              {index === 0 ? null : <p className="m-0 max-w-[64ch] text-fg-2">{t(failure.sentence)}</p>}
              <Note lead={t('wizard.recommend.done.optionalWhy')}>
                <span className="[overflow-wrap:anywhere]">{failure.words}</span>
              </Note>
            </div>
          ))}
        </>
      ) : key === null ? (
        <StepHead
          glyph={<StateGlyph name="ready" size={24} />}
          title={t('wizard.recommend.done.title', { model: setup.label })}
          lead={t('wizard.recommend.done.anotherModel')}
        />
      ) : null}
    </StepShell>
  );
}
