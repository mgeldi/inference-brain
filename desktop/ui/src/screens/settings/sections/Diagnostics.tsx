// Diagnostics: one ZIP for a bug report. The package's typed core is always in it; the logs and the
// request history are the person's choice, off at first, each with what it may hold. The window
// asks for a folder, names the file itself (new every second, so the export never meets an old
// one), and says where it went. It never says the package is clean: the export's own sentence says
// it is redacted on a best-effort basis, and the manifest lists what that does not cover.
import { FileDown } from 'lucide-react';
import { useState } from 'react';

import { DiagnosticsResultSchema, LOGS_BY_DEFAULT, REQUEST_HISTORY_BY_DEFAULT, exportDiagnosticsAction } from '../../../api/diagnostics';
import { useApi } from '../../../app/AppContext';
import { CopyRow } from '../../../components/domain/CopyRow';
import { Button } from '../../../components/ui/Button';
import { Checkbox } from '../../../components/ui/Checkbox';
import { FieldMessage } from '../../../components/ui/Field';
import { Note } from '../../../components/ui/Note';
import { useI18n } from '../../../i18n/react';
import { copyText } from '../../../lib/copyText';
import { MIDDLE_DOT, SPACE } from '../../../lib/symbols';
import { SetRow, SetSection } from '../layout';
import { joinPath, packageFileName } from '../model';
import { useRunAction } from '../useAction';
import { ConfigurationCheck } from './ConfigurationCheck';

export const DIAGNOSTICS_ID = 'diagnostics';

/** A job of the export may take a while on a big log folder. */
const EXPORT_WAIT_MS = 180_000;

interface Written {
  readonly path: string;
  readonly bytes: number;
  readonly files: number;
  readonly logs: boolean;
  readonly history: boolean;
}

type Phase = { readonly kind: 'idle' } | { readonly kind: 'working' } | { readonly kind: 'failed'; readonly message: string } | { readonly kind: 'done'; readonly written: Written };

function Choice({ id, checked, onChange, label, hint }: { readonly id: string; readonly checked: boolean; readonly onChange: (next: boolean) => void; readonly label: string; readonly hint: string }) {
  return (
    <div className="grid gap-1">
      <Checkbox
        id={id}
        label={label}
        checked={checked}
        aria-describedby={`${id}-hint`}
        onCheckedChange={(next) => {
          onChange(next === true);
        }}
      />
      <p id={`${id}-hint`} className="m-0 ml-6 max-w-[72ch] text-xs leading-[18px] text-fg-3">
        {hint}
      </p>
    </div>
  );
}

export function Diagnostics() {
  const { t, format } = useI18n();
  const api = useApi();
  const run = useRunAction();
  const [history, setHistory] = useState(REQUEST_HISTORY_BY_DEFAULT);
  const [logs, setLogs] = useState(LOGS_BY_DEFAULT);
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });

  const create = async (): Promise<void> => {
    let folder: string | null;
    try {
      folder = await api.shell.pickFolder(t('settings.diagnostics.pickTitle'));
    } catch (error) {
      setPhase({ kind: 'failed', message: error instanceof Error ? error.message : t('settings.common.saveFailed') });
      return;
    }
    if (folder === null) return;
    const path = joinPath(folder, packageFileName(new Date()));
    setPhase({ kind: 'working' });
    const outcome = await run(exportDiagnosticsAction(path, { requestHistory: history, logs }), EXPORT_WAIT_MS);
    if (!outcome.ok) {
      setPhase({ kind: 'failed', message: outcome.message ?? t('settings.common.saveFailed') });
      return;
    }
    const result = DiagnosticsResultSchema.safeParse(outcome.result);
    setPhase({
      kind: 'done',
      written: result.success
        ? { path: result.data.destination === '' ? path : result.data.destination, bytes: result.data.bytes, files: result.data.entries.length, logs: result.data.logs, history: result.data.request_history }
        : { path, bytes: 0, files: 0, logs, history },
    });
  };

  const working = phase.kind === 'working';
  const written = phase.kind === 'done' ? phase.written : null;
  return (
    <SetSection id={DIAGNOSTICS_ID} title={t('settings.diagnostics.title')}>
      <ConfigurationCheck />
      <SetRow id="diagnostics-package" label={t('settings.diagnostics.package')} description={t('settings.diagnostics.packageHint')} stack>
        <div className="grid w-full gap-3">
          <p className="m-0 max-w-[72ch] text-fg-2">{t('settings.diagnostics.always')}</p>
          <div className="grid gap-3">
            <Choice id="diagnostics-history" checked={history} onChange={setHistory} label={t('settings.diagnostics.history')} hint={t('settings.diagnostics.historyHint')} />
            <Choice id="diagnostics-logs" checked={logs} onChange={setLogs} label={t('settings.diagnostics.logs')} hint={t('settings.diagnostics.logsHint')} />
          </div>
          <Note>{t('settings.diagnostics.notice')}</Note>
          <details className="group text-xs text-fg-3">
            <summary className="w-fit cursor-pointer rounded-sm text-fg-2 select-none hover:text-fg">{t('settings.diagnostics.notCovered')}</summary>
            <ul className="mt-2 mb-0 grid list-disc gap-1 pl-5 leading-[18px]">
              <li>{t('settings.diagnostics.notCovered1')}</li>
              <li>{t('settings.diagnostics.notCovered2')}</li>
              <li>{t('settings.diagnostics.notCovered3')}</li>
              <li>{t('settings.diagnostics.notCovered4')}</li>
            </ul>
          </details>
          <div className="flex flex-wrap items-center gap-3">
            <Button
              icon={FileDown}
              busy={working}
              disabled={working}
              onClick={() => {
                void create();
              }}
            >
              {working ? t('settings.diagnostics.creating') : t('settings.diagnostics.create')}
            </Button>
          </div>
          {phase.kind === 'failed' ? <FieldMessage tone="error">{phase.message}</FieldMessage> : null}
          {written === null ? null : (
            <div className="grid gap-2" role="status">
              <span className="font-medium">{t('settings.diagnostics.done')}</span>
              <CopyRow value={written.path} copyLabel={t('settings.diagnostics.copyPath')} copiedLabel={t('a11y.copied')} onCopy={copyText} className="max-w-[34rem]" />
              <span className="text-xs text-fg-3">{written.bytes === 0 ? '' : doneDetail(t, format.bytes(written.bytes), written)}</span>
            </div>
          )}
        </div>
      </SetRow>
    </SetSection>
  );
}

function doneDetail(t: ReturnType<typeof useI18n>['t'], size: string, written: Written): string {
  const parts = [t('settings.diagnostics.doneDetail', { size, count: written.files })];
  if (written.logs) parts.push(t('settings.diagnostics.doneLogs'));
  if (written.history) parts.push(t('settings.diagnostics.doneHistory'));
  return parts.join(`${SPACE}${MIDDLE_DOT}${SPACE}`);
}
