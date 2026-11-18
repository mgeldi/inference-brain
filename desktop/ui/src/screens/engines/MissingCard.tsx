// The side panel for an engine that is not installed and has no guided route: what Inference Brain
// can do about it with the actions it has (install the tested version, or adopt one that is already
// on the PC), and what the product says about it.
import { Download, FolderOpen } from 'lucide-react';

import type { JobSnapshot } from '../../api';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { FactRow } from './Facts';
import { InstallProgress } from './InstallProgress';
import type { Missing } from './model';
import { builtHere, COMMA, gapReason, noteWords } from './words';

interface MissingCardProps {
  readonly row: Missing;
  readonly engine: string;
  readonly job: JobSnapshot | null;
  readonly onCancel: (job: JobSnapshot) => void;
  readonly onInstall: (row: Missing) => void;
  readonly onAdopt: (row: Missing) => void;
}

export function MissingCard({ row, engine, job, onCancel, onInstall, onAdopt }: MissingCardProps) {
  const i18n = useI18n();
  const { t } = i18n;
  if (row.incompatibleGpu) {
    return (
      <Card aria-labelledby="engine-card-title">
        <CardHeader title={<span id="engine-card-title">{engine}</span>} level={2} />
        {job === null ? null : <InstallProgress job={job} onCancel={onCancel} />}
        <CardBody><Note>{t('engines.fault.basalt_gpu_incompatible')}</Note></CardBody>
      </Card>
    );
  }
  // An engine that is not installed is set up; the offer **beside** an engine of the owner's own says
  // which version comes and that the engine that is already there stays as it is.
  const title =
    row.beside && row.pinned !== null
      ? t('engines.beside.title', { version: row.pinned })
      : row.installable
        ? t('engines.panel.setUp', { engine })
        : t('engines.panel.adoptTitle', { engine });
  // An engine the product builds on this PC (it says so among its limitations) is not "downloaded".
  const builds = builtHere(row.limitations);
  const line = row.beside
    ? t(builds ? 'engines.beside.lineBuild' : 'engines.beside.line', { engine })
    : row.installable
      ? t(builds ? 'engines.panel.installableBuild' : 'engines.panel.installable', { engine })
      : t('engines.panel.adoptOnly', { engine });
  return (
    <Card aria-labelledby="engine-card-title">
      <CardHeader
        title={<span id="engine-card-title">{title}</span>}
        level={2}
      />
      {job === null ? null : <InstallProgress job={job} onCancel={onCancel} />}
      <CardBody className="grid gap-4">
        <p className="m-0 text-fg-2">{line}</p>
        <div className="flex flex-wrap gap-1.5">
          {row.installable ? (
            <Button size="sm" icon={Download} disabled={job !== null} onClick={() => { onInstall(row); }}>
              {t('engines.panel.installNow')}
            </Button>
          ) : null}
          <Button size="sm" variant={row.installable ? 'ghost' : 'secondary'} icon={FolderOpen} onClick={() => { onAdopt(row); }}>
            {t('engines.panel.adoptNow')}
          </Button>
        </div>
      </CardBody>
      <div className="border-t border-line">
        {row.pinned === null ? null : (
          <FactRow label={t('engines.panel.testedVersion')} token>
            <span className="font-mono text-code tabular-nums">{row.pinned}</span>
          </FactRow>
        )}
        {row.runsOn.length === 0 ? null : <FactRow label={t('engines.panel.runsOn')}>{row.runsOn.join(COMMA)}</FactRow>}
        {row.requirements.length === 0 ? null : (
          <FactRow label={t('engines.panel.needs')} className="items-start">
            <span className="grid gap-1 text-xs/[18px] text-fg-2">
              {row.requirements.map((need) => (
                <span key={need}>{noteWords(i18n, need)}</span>
              ))}
            </span>
          </FactRow>
        )}
        {row.telemetry.state === 'gap' ? (
          <FactRow label={t('engines.details.figures')} className="items-start">
            <span className="text-xs/[18px] text-fg-2">{gapReason(row.telemetry, i18n)}</span>
          </FactRow>
        ) : null}
      </div>
      {row.limitations.length === 0 ? null : (
        <div className="grid gap-1.5 border-t border-line px-4 py-3">
          {row.limitations.map((limit) => (
            <Note key={limit}>{noteWords(i18n, limit)}</Note>
          ))}
        </div>
      )}
    </Card>
  );
}
