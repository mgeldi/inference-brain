// "Export the model list" (the last row of General): the portable catalog (the models, engines and presets with their settings,
// paths cut down to names, nothing a key or a password) written as a new file. The window asks for a
// folder, names the file itself (new every second, because the export never replaces a file), and
// says where it went.
import { FileDown } from 'lucide-react';
import { useState } from 'react';

import { useApi } from '../../../app/AppContext';
import { CopyRow } from '../../../components/domain/CopyRow';
import { Button } from '../../../components/ui/Button';
import { FieldMessage } from '../../../components/ui/Field';
import { useI18n } from '../../../i18n/react';
import { copyText } from '../../../lib/copyText';
import { catalogFileName, exportCatalogAction, writtenPath } from '../catalogExport';
import { SetRow } from '../layout';
import { joinPath } from '../model';
import { useRunAction } from '../useAction';

type Phase =
  | { readonly kind: 'idle' }
  | { readonly kind: 'working' }
  | { readonly kind: 'failed'; readonly message: string }
  | { readonly kind: 'done'; readonly path: string };

export function CatalogExport() {
  const { t } = useI18n();
  const api = useApi();
  const run = useRunAction();
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });

  const failed = (reason: string | null): void => {
    setPhase({ kind: 'failed', message: reason === null || reason === '' ? t('settings.general.catalog.failedNone') : t('settings.general.catalog.failed', { reason }) });
  };

  const exportList = async (): Promise<void> => {
    let folder: string | null;
    try {
      folder = await api.shell.pickFolder(t('settings.general.catalog.pickTitle'));
    } catch (error) {
      failed(error instanceof Error ? error.message : null);
      return;
    }
    if (folder === null) return;
    const path = joinPath(folder, catalogFileName(new Date()));
    setPhase({ kind: 'working' });
    const outcome = await run(exportCatalogAction(path));
    if (!outcome.ok) {
      failed(outcome.message);
      return;
    }
    setPhase({ kind: 'done', path: writtenPath(outcome.result, path) });
  };

  const working = phase.kind === 'working';
  return (
    <SetRow id="general-export" label={t('settings.general.catalog.title')} description={t('settings.general.catalog.hint')} stack>
      <div className="grid w-full gap-3">
        <div className="flex flex-wrap items-center gap-3">
          <Button
            icon={FileDown}
            busy={working}
            disabled={working}
            onClick={() => {
              void exportList();
            }}
          >
            {working ? t('settings.general.catalog.working') : t('settings.general.catalog.action')}
          </Button>
        </div>
        {phase.kind === 'failed' ? <FieldMessage tone="error">{phase.message}</FieldMessage> : null}
        {phase.kind === 'done' ? (
          <div className="grid gap-2" role="status">
            <span className="font-medium">{t('settings.diagnostics.done')}</span>
            <CopyRow value={phase.path} copyLabel={t('settings.diagnostics.copyPath')} copiedLabel={t('a11y.copied')} onCopy={copyText} className="max-w-[34rem]" />
          </div>
        ) : null}
      </div>
    </SetRow>
  );
}
