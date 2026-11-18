// The "Status" column of a row: how far the build is known (tested and pinned, untested), what is
// on offer (a newer version, as a dot and words), and what the engine says of its request figures.
// While an install runs it is the progress: the stage, the percent and the size, as text beside a bar.
import { Cpu, Info, Pin, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';

import type { JobSnapshot } from '../../api';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Icon } from '../../components/ui/Icon';
import { Progress } from '../../components/ui/Progress';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import { cn } from '../../lib/cn';
import type { Build, Missing, Row, System } from './model';
import { percentOf } from './model';
import { isGuided } from './rowActions';
import { computeWhy, gapLine, gapReason } from './words';

const LINE = 'flex items-start gap-1.5 text-xs leading-[18px]';

function Line({ icon, children, sub = false, tone }: { readonly icon?: ReactNode; readonly children: ReactNode; readonly sub?: boolean; readonly tone?: string }) {
  return (
    <span className={cn(LINE, sub ? 'text-fg-3 group-aria-selected/row:text-fg-2' : 'text-fg-2', tone)}>
      {icon === undefined ? null : <span className="mt-[3px] flex-none">{icon}</span>}
      <span className="min-w-0">{children}</span>
    </span>
  );
}

function Version({ children }: { readonly children: ReactNode }) {
  return <span className="font-mono text-code tabular-nums">{children}</span>;
}

/**
 * A build the catalog defines by hand: where it comes from, and how its own version stands to the
 * one Inference Brain tested. The facts' verdict is not used: a configured build is judged by its
 * version alone, and says so in words that need no explanation of "tested".
 */
function configuredLines(build: Build, i18n: I18n): ReactNode {
  const { t } = i18n;
  const version = build.runtime.version;
  // A program that is gone has no version to compare: the row says where it comes from and why it is broken, no more.
  const pinned = build.status === 'broken' ? null : build.pinned;
  return (
    <>
      <Line>{t('engines.status.configured')}</Line>
      {version === '' && build.status !== 'broken' ? <Line sub>{t('engines.status.versionUnknown')}</Line> : null}
      {pinned === null ? null : version !== '' && version === pinned ? (
        <Line sub icon={<Icon icon={Pin} size={12} />}>
          {t('engines.status.sameAsTested')}
        </Line>
      ) : (
        <Line sub>
          <Mono text={t('engines.status.testedIs', { version: pinned })} literal={pinned} />
        </Line>
      )}
    </>
  );
}

function verificationLine(build: Build, i18n: I18n): ReactNode {
  const { t } = i18n;
  if (build.runtime.ownership === 'configured') return configuredLines(build, i18n);
  switch (build.verification) {
    case 'tested':
      return (
        <Line icon={<Icon icon={Pin} size={12} />}>
          {build.pinned !== null && build.pinned === build.runtime.version ? t('engines.status.testedPinned') : t('engines.status.tested')}
        </Line>
      );
    case 'untested':
      return (
        <Line icon={<Icon icon={TriangleAlert} size={12} className="text-warn" />} tone="text-warn-fg">
          {t('engines.status.untested')}
        </Line>
      );
    case 'unverified':
      if (build.answeredHere) return <Line>{t('engines.status.answeredHere')}</Line>;
      return <Line>{t(build.runtime.ownership === 'managed' ? 'engines.status.installChecked' : 'engines.status.unverified')}</Line>;
    case 'unknown':
      return <Line>{build.runtime.ownership === 'managed' ? t('engines.status.installedByApp') : t('engines.status.adoptedKept')}</Line>;
  }
}

function updateLine(build: Build, i18n: I18n): ReactNode {
  const { update } = build;
  if (update === null) return null;
  const words = update.kind === 'pinned' ? i18n.t('engines.status.updatePinned', { version: update.version }) : i18n.t('engines.status.updateOffer', { version: update.version });
  return (
    <span className="inline-flex items-center gap-1.5 text-xs leading-[18px] whitespace-nowrap text-fg-2 max-[1099px]:whitespace-normal">
      <span aria-hidden="true" className="size-1.5 flex-none rounded-full bg-iris" />
      {words}
    </span>
  );
}

/** That the build runs on the processor although the PC has a card, and why: the reason is the line's tooltip. */
function computeLine(build: Build, i18n: I18n): ReactNode {
  const why = computeWhy(i18n, build.compute);
  if (why === null) return null;
  return (
    <Line sub icon={<Icon icon={Cpu} size={12} />}>
      <span data-compute="processor" title={why}>
        {i18n.t('engines.compute.processor')}
      </span>
    </Line>
  );
}

function BuildLines({ build, i18n }: { readonly build: Build; readonly i18n: I18n }) {
  const { t } = i18n;
  const gap = build.telemetry.state === 'gap' ? build.telemetry : null;
  return (
    <>
      {verificationLine(build, i18n)}
      {computeLine(build, i18n)}
      {build.verification === 'untested' && build.runtime.ownership !== 'configured' ? <Line sub>{t('engines.status.untestedWhy')}</Line> : null}
      {updateLine(build, i18n)}
      {build.status === 'broken' && build.verification !== 'unknown' && build.runtime.ownership !== 'configured' ? (
        <Line sub>
          <Version>{build.runtime.version}</Version>
        </Line>
      ) : null}
      {gap === null ? null : (
        <Line sub icon={<Icon icon={Info} size={12} />}>
          <span title={gapReason(gap, i18n)}>{gapLine(gap, i18n)}</span>
        </Line>
      )}
    </>
  );
}

/** `text` with `literal` set in the mono face: a version is a string a person may type exactly. */
function Mono({ text, literal }: { readonly text: string; readonly literal: string }) {
  const at = literal === '' ? -1 : text.indexOf(literal);
  if (at < 0) return <>{text}</>;
  return (
    <>
      {text.slice(0, at)}
      <Version>{literal}</Version>
      {text.slice(at + literal.length)}
    </>
  );
}

function MissingLines({ row, system, i18n }: { readonly row: Missing; readonly system: System; readonly i18n: I18n }) {
  const { t } = i18n;
  const guided = isGuided(row, system);
  const adoptOnly = !row.installable && !guided;
  return (
    <>
      {row.pinned === null ? (
        adoptOnly ? <Line>{t('engines.status.adoptOnly')}</Line> : null
      ) : (
        <Line>
          <Mono text={t('engines.status.testedVersion', { version: row.pinned })} literal={row.pinned} />
        </Line>
      )}
      {guided ? <Line sub>{t('engines.status.onlyWsl')}</Line> : null}
      {adoptOnly && row.pinned !== null ? <Line sub>{t('engines.status.adoptOnly')}</Line> : null}
    </>
  );
}

function Installing({ job, i18n }: { readonly job: JobSnapshot; readonly i18n: I18n }) {
  const { t, format } = i18n;
  // A tool compiles the engine: no bytes, no rate, no time left, so no percent and no bar, only that it works.
  if (job.stage === 'building') {
    return (
      <Line icon={<StateGlyph name="loading" size={12} color="quiet" />}>
        <span className="font-medium text-fg">{t('engines.status.building')}</span>
      </Line>
    );
  }
  const percent = percentOf(job);
  const stage = t('engines.status.installing');
  const detail =
    job.total_bytes === null || job.total_bytes === 0
      ? null
      : t('engines.status.progressSize', { done: format.bytes(job.downloaded_bytes), total: format.bytes(job.total_bytes) });
  return (
    <>
      <Line>
        <span className="font-medium text-fg">{stage}</span>
        <span aria-hidden="true"> {MIDDLE_DOT} </span>
        <span className="tabular-nums">{percent === null ? t('engines.status.preparing') : format.percent(percent / 100)}</span>
      </Line>
      <Progress className="my-0.5 w-full max-w-[200px]" value={percent ?? 0} label={stage} />
      {detail === null ? null : <Line sub>{detail}</Line>}
    </>
  );
}

interface StatusCellProps {
  readonly row: Row;
  readonly system: System;
  readonly job: JobSnapshot | null;
}

export function StatusCell({ row, system, job }: StatusCellProps) {
  const i18n = useI18n();
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      {job !== null ? (
        <Installing job={job} i18n={i18n} />
      ) : row.incompatibleGpu ? (
        <Line>{i18n.t('engines.status.incompatible')}</Line>
      ) : row.kind === 'build' ? (
        <BuildLines build={row} i18n={i18n} />
      ) : (
        <MissingLines row={row} system={system} i18n={i18n} />
      )}
    </div>
  );
}
