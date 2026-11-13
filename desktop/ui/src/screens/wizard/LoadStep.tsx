// Step six: what the daemon is doing. The engine is there (the earlier steps saw to it), the
// model's file is here or on its way, and the model is starting; each line is read from the
// snapshots, so it says the same whether the window stayed open or was closed and opened again.
// Closing it changes nothing about the start: this step only watches. The daemon's own words come
// through when it turns the start down or the model does not come up.
import type { ReactNode } from 'react';

import type { ModelRow, ProductSnapshot, RuntimeRegistration } from '../../api';
import { useApi, useAppState } from '../../app/AppContext';
import { describeLive, liveStateOf } from '../../app/liveState';
import { StateGlyph } from '../../components/state/StateGlyph';
import type { GlyphName } from '../../components/state/glyphs';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { Progress } from '../../components/ui/Progress';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { familyOf } from '../engines/model';
import { familyName } from '../engines/words';
import { addressOf } from '../home/homeData';
import { useJob } from '../home/useHomeActions';
import { useGateway } from '../home/useHomeData';
import { bytesText } from '../models/words';
import { displacedSetup } from './displaced';
import { phasesOf, percentOf, serviceStopped, type EnginePhase, type FilePhase, type Phase, type PhaseState, type StartPhase } from './load';
import type { Nav } from './nav';
import { StepHead, StepShell } from './StepShell';
import { WaitFailure } from './WaitFailure';
import { useWaitLimit } from './waitLimit';
import { gbFromMib } from '../../lib/size';


interface LineProps {
  readonly glyph: GlyphName;
  readonly progress?: number;
  readonly title: string;
  readonly detail?: string;
  /** The bar under the line, as a percent. */
  readonly bar?: number | null;
  readonly dim?: boolean;
  readonly children?: ReactNode;
}

function Line({ glyph, progress, title, detail, bar, dim = false, children }: LineProps) {
  const { t } = useI18n();
  return (
    <li className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1.5 border-t border-line px-4 py-3.5 first:border-t-0">
      <StateGlyph name={glyph} {...(progress === undefined ? {} : { progress })} />
      <span className={dim ? 'text-fg-2' : undefined}>{title}</span>
      {detail === undefined ? <span /> : <span className="text-xs whitespace-nowrap text-fg-3 tabular-nums max-[719px]:whitespace-normal">{detail}</span>}
      {bar === undefined || bar === null ? null : <Progress className="col-[2/4]" value={bar} label={title} />}
      {bar === null ? <span className="col-[2/4] text-xs text-fg-3">{t('wizard.load.starting')}</span> : null}
      {children === undefined ? null : <div className="col-[2/4]">{children}</div>}
    </li>
  );
}

/** The line under the engine: its version and where it came from. */
function engineDetail(runtime: RuntimeRegistration, t: I18n['t']): string {
  if (runtime.ownership === 'configured') {
    return runtime.version === '' ? t('wizard.load.engineConfiguredUnknown') : t('wizard.load.engineConfigured', { version: runtime.version });
  }
  return t(runtime.ownership === 'adopted' ? 'wizard.load.engineAdopted' : 'wizard.load.engineManaged', { version: runtime.version });
}

const GLYPH: Readonly<Record<PhaseState, GlyphName>> = { done: 'ready', active: 'loading', waiting: 'stopped', failed: 'failed' };

function EngineLine({ phase }: { readonly phase: EnginePhase }) {
  const i18n = useI18n();
  const { t } = i18n;
  const { runtime } = phase;
  if (runtime === null) return <Line glyph="stopped" dim title={t('wizard.load.engineWaiting')} />;
  const family = familyOf(runtime.backend);
  const engine = family === null ? runtime.label : familyName(i18n, family.id);
  const detail = engineDetail(runtime, t);
  return <Line glyph="ready" title={t('wizard.load.engine', { engine })} detail={detail} />;
}

function amount(i18n: I18n, done: number, total: number | null, percent: number | null, format: (bytes: number) => string): string {
  if (total === null || percent === null) return format(done);
  return i18n.t('wizard.load.amount', { done: format(done), total: format(total), percent });
}

function FileLine({ phase, name }: { readonly phase: FilePhase; readonly name: string }) {
  const i18n = useI18n();
  const { t } = i18n;
  if (phase.state === 'done') {
    return <Line glyph="ready" title={t('wizard.load.file.done', { model: name })} {...(phase.bytes === null ? {} : { detail: bytesText(phase.bytes, i18n) })} />;
  }
  const download = phase.download;
  if (download === null) return <Line glyph="stopped" dim title={t('wizard.load.file.waiting', { model: name })} />;
  const { job } = download;
  const detail = amount(i18n, job.downloaded_bytes, job.total_bytes, download.percent, (bytes) => bytesText(bytes, i18n));
  return <Line glyph="dl" {...(download.percent === null ? {} : { progress: download.percent })} title={t('wizard.load.file.active', { model: name })} detail={detail} bar={download.percent ?? 0} />;
}

export function StartLine({
  phase,
  name,
  words,
  other,
  onRetry,
}: {
  readonly phase: StartPhase;
  readonly name: string;
  readonly words: string | null;
  /** The model an app's request started in place of this one, once the start is over; else `null`. */
  readonly other: string | null;
  readonly onRetry: () => void;
}) {
  const i18n = useI18n();
  const { t } = i18n;
  const title = t(`wizard.load.start.${phase.state}`, { model: name });
  if (phase.state === 'waiting') return <Line glyph="stopped" dim title={title} />;
  // The daemon is ready, but with the model an app asked for: the set-up one is not loaded.
  if (phase.state === 'done' && other !== null) return <Line glyph="stopped" title={t('wizard.done.displaced', { model: name, other })} />;
  if (phase.state === 'done') return <Line glyph="ready" title={title} />;
  if (phase.state === 'failed') {
    return (
      <Line glyph="failed" title={title}>
        <div className="flex flex-wrap items-center gap-3">
          <span role="alert" className="min-w-0 flex-1 text-xs text-bad-fg [overflow-wrap:anywhere]">
            {words === null ? t('wizard.load.serviceStopped') : words === '' ? t('wizard.load.refusedNone') : t('wizard.load.refused', { words })}
          </span>
          <Button size="sm" onClick={onRetry}>
            {t('wizard.load.retry')}
          </Button>
        </div>
      </Line>
    );
  }
  const percent = percentOf(phase.loadedMib, phase.expectedMib);
  const detail =
    percent === null || phase.loadedMib === null || phase.expectedMib === null
      ? undefined
      : amount(i18n, phase.loadedMib, phase.expectedMib, percent, (mib) => gbFromMib(i18n, mib));
  return <Line glyph={GLYPH[phase.state]} title={title} {...(detail === undefined ? {} : { detail })} bar={percent} />;
}

function phaseOf(phases: readonly Phase[], kind: Phase['kind']): Phase | undefined {
  return phases.find((phase) => phase.kind === kind);
}

/** Step six: loading. */
export function LoadStep({ product, nav }: { readonly product: ProductSnapshot; readonly nav: Nav }) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const dashboard = useAppState((state) => state.dashboard);
  const connection = useAppState((state) => state.connection);
  const gateway = useGateway();
  const job = useJob(nav.starter.jobId);
  const row: ModelRow | null = dashboard?.models.models.find((candidate) => candidate.key === nav.modelKey) ?? null;
  const live = liveStateOf({ connection, dashboard, product });
  const phases = phasesOf({ product, dashboard, row, live });
  const name = row === null ? (nav.modelKey ?? '') : row.display_name === '' ? row.key : row.display_name;
  const start = phaseOf(phases, 'start');
  // The daemon can turn a start down after it accepted the request: the job fails and says why.
  const turnedDown = job?.status === 'failed' && live.kind !== 'ready' && live.kind !== 'loading' && live.kind !== 'restoring';
  // The daemon can also die after it accepted the start (the job is done by then): the step says so, and
  // offers the start again, instead of waiting for a service that is not there.
  const stopped = serviceStopped(live, dashboard);
  // After the start was accepted the service has to answer; a first answer that does not come is said,
  // with the start offered again, and not waited for without end.
  const unheard = nav.starter.jobId !== null && dashboard === null;
  const wait = useWaitLimit(unheard);
  const startPhase: StartPhase | undefined =
    start?.kind !== 'start' ? undefined : turnedDown || stopped ? { ...start, state: 'failed' } : start;
  const words = stopped && !turnedDown ? null : turnedDown ? (job.error ?? job.message).trim() : (startPhase?.failure ?? '');
  const done = startPhase?.state === 'done';
  // An app's request can switch the port to another model while this start loads: the line then
  // says the set-up model was stopped again, never that it is loaded (step 7 says the same).
  const displaced = done && displacedSetup(dashboard?.models.models ?? [], nav.modelKey, live.model?.key ?? null) !== null;
  const other = displaced ? describeLive(live, i18n).name : null;
  const engine = phaseOf(phases, 'engine');
  const file = phaseOf(phases, 'file');
  const retry = (): void => {
    if (nav.modelKey !== null) void nav.starter.start(nav.modelKey);
  };
  return (
    <StepShell
      step="load"
      onGo={nav.go}
      onBack={nav.back}
      backDisabled={startPhase?.state === 'active'}
      primary={
        done
          ? { label: t('wizard.load.next'), onClick: nav.next }
          : {
              label: t('wizard.load.background'),
              variant: 'secondary',
              onClick: () => {
                void api.shell.hide();
              },
            }
      }
    >
      <StepHead title={t(done ? 'wizard.load.titleDone' : 'wizard.load.title')} lead={t(displaced ? 'wizard.load.leadDisplaced' : done ? 'wizard.load.leadDone' : 'wizard.load.lead')} />
      {wait.expired ? (
        <WaitFailure
          words="wizard.wait.start"
          onRetried={wait.again}
          retry={async () => {
            if (nav.modelKey === null) return '';
            const started = await nav.starter.start(nav.modelKey);
            return started.ok ? null : started.words;
          }}
        />
      ) : null}
      <Card aria-label={t('wizard.load.group')}>
        <ul aria-live="polite" className="m-0 list-none p-0">
          {engine?.kind === 'engine' ? <EngineLine phase={engine} /> : null}
          {file?.kind === 'file' ? <FileLine phase={file} name={name} /> : null}
          {startPhase === undefined ? null : <StartLine phase={startPhase} name={name} words={words} other={other} onRetry={retry} />}
        </ul>
      </Card>
      {gateway === null ? null : (
        <Note className="mt-4" lead={t('wizard.load.addressLead')}>
          {t('wizard.load.addressBody')} <code className="font-mono text-code text-fg-2">{addressOf(gateway)}</code>
        </Note>
      )}
    </StepShell>
  );
}
