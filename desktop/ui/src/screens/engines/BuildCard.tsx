// The side panel for an installed build: what it is, where it is, what runs on it and how far it is
// known. A build that does not work says why first, and what can be done about it with the actions
// there are. While an install over it runs, the panel shows the progress and the way to cancel.
import { ArrowRightLeft, RefreshCw, Wrench } from 'lucide-react';

import type { JobSnapshot, ProductSnapshot } from '../../api';
import type { BuildSwitch } from '../../api/engines';
import { KeyValueRow } from '../../components/domain/KeyValueRow';
import { StatusPill } from '../../components/state/StatusPill';
import { Button } from '../../components/ui/Button';
import { Card, CardHeader } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { FactRow } from './Facts';
import { InstallProgress } from './InstallProgress';
import { MIDDLE_DOT } from '../../lib/symbols';
import { copyText } from './clipboard';
import { shownPath } from '../../lib/pathText';
import type { Build } from './model';
import { moveNames } from './moveModels';
import { repairByReinstall } from './rowActions';
import { COMMA, causeWords, computeWhy, gapReason, modelFormatWords, engineTitle, switchLabel } from './words';

interface BuildCardProps {
  readonly build: Build;
  readonly family: string;
  readonly product: ProductSnapshot;
  readonly job: JobSnapshot | null;
  readonly onRepair: (build: Build) => void;
  readonly onSwitch: (build: Build, offer?: BuildSwitch) => void;
  readonly onCheckAgain: () => void;
  readonly onCancel: (job: JobSnapshot) => void;
  /** An engine of the configuration offers its own removal in the panel too (F13): the same confirm dialog the row's menu opens. */
  readonly onRemove: (build: Build) => void;
  /** Other builds of this engine's kind with models on them, whose models this build can take over (EN5). */
  readonly sources: readonly Build[];
  /** Asks to move the models of `source` onto this build: the screen opens the confirm. */
  readonly onMove: (source: Build) => void;
}

/** The way an engine of the owner's configuration leaves the page: its entry, never its files (F13). */
function ConfiguredRemoval({ build, onRemove, i18n }: { readonly build: Build; readonly onRemove: BuildCardProps['onRemove']; readonly i18n: I18n }) {
  const { t } = i18n;
  if (build.runtime.ownership !== 'configured') return null;
  return (
    <div className="grid gap-1 border-t border-line px-4 py-3">
      <div>
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            onRemove(build);
          }}
        >
          {t('engines.action.removeConfigured')}
        </Button>
      </div>
      <span className="text-xs leading-4 text-fg-3">{t('engines.remove.bodyConfigured')}</span>
    </div>
  );
}

/** EN5: the models of another build of this engine move here in one step, after a confirm. */
function MoveHere({ build, family, sources, onMove, i18n }: { readonly build: Build; readonly family: string; readonly sources: readonly Build[]; readonly onMove: BuildCardProps['onMove']; readonly i18n: I18n }) {
  if (sources.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-1.5 border-t border-line px-4 py-3" data-move-here>
      {sources.map((source) => (
        <Button
          key={source.runtime.id}
          size="sm"
          icon={ArrowRightLeft}
          onClick={() => {
            onMove(source);
          }}
        >
          {i18n.t('engines.action.moveHere', { source: moveNames(source, build, family, i18n).source })}
        </Button>
      ))}
    </div>
  );
}

function stateOf(build: Build, i18n: I18n): { state: 'ready' | 'stopped' | 'failed'; label: string } {
  const { t } = i18n;
  if (build.incompatibleGpu) return { state: 'stopped', label: t('engines.status.incompatible') };
  if (build.status === 'broken') return { state: 'failed', label: t('engines.build.stateBroken') };
  // The pill, like the glyph of the row, is the build's health; its words say whether a model runs on it.
  if (build.status === 'running') return { state: 'ready', label: t('engines.build.stateRunning') };
  return { state: build.healthKnown ? 'ready' : 'stopped', label: t('engines.build.stateIdle') };
}

function Broken({ build, onRepair, onCheckAgain, i18n }: { readonly build: Build; readonly onRepair: BuildCardProps['onRepair']; readonly onCheckAgain: () => void; readonly i18n: I18n }) {
  const { t } = i18n;
  if (build.health.state !== 'broken') return null;
  const reinstall = repairByReinstall(build);
  return (
    <div className="grid gap-3 border-b border-line px-4 py-3">
      <p className="m-0 text-bad-fg">
        <b className="font-medium">{t('engines.details.brokenLead')} </b>
        {causeWords(build.health, i18n)}
      </p>
      {reinstall ? null : (
        <p className="m-0 text-xs text-fg-3">{t(build.runtime.ownership === 'configured' ? 'engines.reason.repairConfigured' : 'engines.reason.repairAdopted')}</p>
      )}
      <div className="flex flex-wrap gap-1.5">
        {reinstall ? (
          <Button size="sm" icon={Wrench} onClick={() => { onRepair(build); }}>
            {t('engines.action.reinstall')}
          </Button>
        ) : null}
        <Button size="sm" variant="ghost" icon={RefreshCw} onClick={onCheckAgain}>
          {t('engines.panel.checkAgain')}
        </Button>
      </div>
    </div>
  );
}

/** The build runs on the processor although the PC has a card: why, and the build that would use it. */
function OnTheProcessor({ build, onSwitch, i18n }: { readonly build: Build; readonly onSwitch: BuildCardProps['onSwitch']; readonly i18n: I18n }) {
  const { t } = i18n;
  const why = computeWhy(i18n, build.compute);
  if (why === null) return null;
  const label = switchLabel(i18n, build.compute);
  return (
    <div className="grid gap-3 border-b border-line px-4 py-3" data-compute="processor">
      <Note lead={t('engines.compute.lead')}>{why}</Note>
      {label === null ? null : (
        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            icon={ArrowRightLeft}
            onClick={() => {
              onSwitch(build);
            }}
          >
            {label}
          </Button>
          <span className="text-xs text-fg-3">{t(build.compute?.switch?.kept === true ? 'engines.compute.switchBackHint' : 'engines.compute.switchHint')}</span>
        </div>
      )}
    </div>
  );
}

/** A build the person may choose besides the one on offer (ROCm for an AMD card): the hint says it is untested, and nothing is installed until the button is pressed. */
function OptIn({ build, onSwitch, i18n }: { readonly build: Build; readonly onSwitch: BuildCardProps['onSwitch']; readonly i18n: I18n }) {
  const { t } = i18n;
  const offer = build.compute?.optional ?? null;
  const label = switchLabel(i18n, build.compute, 'optional');
  if (offer === null || label === null) return null;
  return (
    <div className="grid gap-3 border-b border-line px-4 py-3" data-compute="optional">
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          icon={ArrowRightLeft}
          onClick={() => {
            onSwitch(build, offer);
          }}
        >
          {label}
        </Button>
        <span className="text-xs text-fg-3">{t('engines.compute.optInHint')}</span>
      </div>
    </div>
  );
}

/** Where the build came from, in words. */
function originWords(ownership: Build['runtime']['ownership'], t: I18n['t']): string {
  if (ownership === 'managed') return t('engines.details.originManaged');
  return ownership === 'configured' ? t('engines.details.originConfigured') : t('engines.details.originAdopted');
}

/** For a build of the configuration: the version Inference Brain tested, and whether this build is it. */
function TestedRow({ build, t }: { readonly build: Build; readonly t: I18n['t'] }) {
  // A program that is gone is no build to compare with the tested one.
  if (build.runtime.ownership !== 'configured' || build.pinned === null || build.status === 'broken') return null;
  const same = build.runtime.version !== '' && build.runtime.version === build.pinned;
  return (
    <FactRow label={t('engines.details.verification')}>
      <span>
        <span className="font-mono text-code tabular-nums">{build.pinned}</span>
        <span className="text-fg-3"> {MIDDLE_DOT} {t(same ? 'engines.details.matchesTested' : 'engines.details.differsTested')}</span>
      </span>
    </FactRow>
  );
}

export function BuildCard({ build, family, product, job, onRepair, onSwitch, onCheckAgain, onCancel, onRemove, sources, onMove }: BuildCardProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const { runtime } = build;
  const status = stateOf(build, i18n);
  const formats = (product.support.find((entry) => entry.backend === runtime.backend)?.model_formats ?? []).map((code) => modelFormatWords(i18n, code));
  const figures =
    build.telemetry.state === 'gap' ? gapReason(build.telemetry, i18n) : build.telemetry.state === 'reported' ? t('engines.details.figuresReported') : t('engines.details.figuresUnknown');
  const copy = (value: string) => copyText(value);
  // The engine once: "Strata", "Strata (cuda13)", "NInfer ninfer-gsq" — never "Strata strata".
  const title = engineTitle(runtime, family, i18n);
  return (
    <Card aria-labelledby="engine-card-title">
      <CardHeader
        title={<span id="engine-card-title">{title}</span>}
        meta={<StatusPill state={status.state} label={status.label} />}
        level={2}
      />
      {job === null ? null : <InstallProgress job={job} onCancel={onCancel} />}
      {build.incompatibleGpu ? (
        <div className="border-b border-line px-4 py-3">
          <Note>{t('engines.fault.basalt_gpu_incompatible')}</Note>
        </div>
      ) : <Broken build={build} onRepair={onRepair} onCheckAgain={onCheckAgain} i18n={i18n} />}
      <OnTheProcessor build={build} onSwitch={onSwitch} i18n={i18n} />
      <OptIn build={build} onSwitch={onSwitch} i18n={i18n} />
      {!build.incompatibleGpu && runtime.ownership === 'managed' && build.verification !== 'tested' && build.status !== 'broken' ? (
        <div className="border-b border-line px-4 py-3">
          <Note>{t(build.answeredHere ? 'engines.details.answeredHere' : 'engines.details.installChecked')}</Note>
        </div>
      ) : null}
      {!build.incompatibleGpu && build.verification === 'untested' ? (
        <div className="border-b border-line px-4 py-3">
          <Note lead={t('engines.status.untested')}>{t('engines.details.untestedBody')}</Note>
        </div>
      ) : null}
      <div>
        {runtime.version === '' ? (
          <FactRow label={t('engines.details.version')}>
            <span className="text-fg-3">{t('engines.details.versionUnknown')}</span>
          </FactRow>
        ) : (
          <KeyValueRow label={t('engines.details.version')} value={runtime.version} copyLabel={t('engines.details.copyVersion')} copiedLabel={t('engines.guided.copied')} onCopy={copy} />
        )}
        <FactRow label={t('engines.details.origin')}>{originWords(runtime.ownership, t)}</FactRow>
        <TestedRow build={build} t={t} />
        <KeyValueRow label={t('engines.details.program')} value={runtime.program} valueSlot={shownPath(runtime.program)} valueTitle={shownPath(runtime.program)} copyLabel={t('engines.action.copyPath')} copiedLabel={t('engines.guided.copied')} onCopy={copy} />
        {build.runsOn.length === 0 ? null : <FactRow label={t('engines.details.runsOn')}>{build.runsOn.join(COMMA)}</FactRow>}
        {formats.length === 0 ? null : <FactRow label={t('engines.details.formats')}>{formats.join(COMMA)}</FactRow>}
        <FactRow label={t('engines.details.models')}>
          <span className="tabular-nums">{build.models}</span>
        </FactRow>
        <FactRow label={t('engines.details.earlier')}>
          {build.previous === null ? <span className="text-fg-3">{t('engines.details.earlierNone')}</span> : <span className="font-mono text-code">{build.previous}</span>}
        </FactRow>
        <FactRow label={t('engines.details.figures')} className="items-start">
          <span className={build.telemetry.state === 'gap' ? 'text-xs/[18px] text-fg-2' : undefined}>{figures}</span>
        </FactRow>
      </div>
      <MoveHere build={build} family={family} sources={sources} onMove={onMove} i18n={i18n} />
      <ConfiguredRemoval build={build} onRemove={onRemove} i18n={i18n} />
    </Card>
  );
}

