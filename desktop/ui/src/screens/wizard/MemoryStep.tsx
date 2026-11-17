// Step five: memory and speed. The two settings and the estimate beside them are the model page's
// own (`useModelDetail`, the slider, the preset and the rail), so the numbers are the ones the
// library worked out and the wording is the model page's. "Set up" saves what was changed with the
// same edit the model page makes, then starts the model; what the loading step shows is the
// dashboard's. A model that is already running is not started again.
import { useState } from 'react';

import type { ModelRow } from '../../api';
import type { I18n } from '../../i18n';
import { rowEngineName } from '../engines/words';
import { faultOfKey, faultSentence } from '../models/fault';
import { useAppState } from '../../app/AppContext';
import { Card } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { PresetControl } from '../model-detail/ChoiceControls';
import { ContextControl } from '../model-detail/ContextControl';
import { EstimateRail } from '../model-detail/EstimateRail';
import { useModelDetail } from '../model-detail/useModelDetail';
import type { Nav } from './nav';
import { WaitFailure } from './WaitFailure';
import { useWaitLimit } from './waitLimit';
import { offBecause, StepHead, StepShell } from './StepShell';

/**
 * Why "Set up" is off, beside it: the chosen row's fault when it cannot start as it is set up (the
 * card's sentence, never "the model is being added"), a memory that does not fit, or the wait for
 * the estimate; `null` when it is on.
 */
export function memoryReason(input: { readonly fault: string | null; readonly ready: boolean; readonly nofit: boolean }, i18n: I18n): string | null {
  if (input.fault !== null) return input.fault;
  if (input.nofit) return i18n.t('wizard.memory.nofit');
  return input.ready ? null : i18n.t('wizard.memory.waiting');
}

function Body({ row, nav }: { readonly row: ModelRow; readonly nav: Nav }) {
  const i18n = useI18n();
  const { t } = i18n;
  const product = useAppState((state) => state.product);
  const cardFault = faultOfKey(product, row.key);
  const fault = cardFault === null ? null : faultSentence(cardFault, rowEngineName(i18n, row), i18n);
  // The setup offers the length the model was trained for and no extension: it must end in a model that starts on the first try (the model page offers more).
  const detail = useModelDetail(row, { extension: false });
  const [busy, setBusy] = useState(false);
  const [startFailure, setStartFailure] = useState<string | null>(null);
  const verdict = detail.rail?.verdict.kind ?? null;
  const ready = detail.shown !== null && detail.error === null && !detail.pending;
  const phase = detail.apply.phase;
  const saveWords = phase.kind === 'save-failed' || phase.kind === 'restart-failed' ? phase.words : null;

  const begin = async (): Promise<void> => {
    setBusy(true);
    setStartFailure(null);
    const saved = detail.edits.length === 0 ? true : await detail.save();
    if (!saved) {
      setBusy(false);
      return;
    }
    // A model that is loaded or loading already runs what was saved (a save restarts it).
    const started = detail.running ? { ok: true as const } : await nav.starter.start(row.key);
    setBusy(false);
    if (started.ok) nav.go('load');
    else setStartFailure(started.words === '' ? t('wizard.memory.startFailedNone') : t('wizard.memory.startFailed', { words: started.words }));
  };
  const reason = memoryReason({ fault, ready, nofit: verdict === 'nofit' }, i18n);
  return (
    <StepShell
      step="memory"
      wide
      onGo={nav.go}
      onBack={nav.back}
      backDisabled={busy}
      primary={{
        label: t('wizard.memory.start'),
        busy,
        onClick: () => {
          void begin();
        },
        ...offBecause(reason),
      }}
    >
      <StepHead title={t('wizard.memory.title')} lead={t('wizard.memory.lead')} />
      <div className="@container">
        <div className="grid items-start gap-4 @min-[900px]:grid-cols-[minmax(0,664px)_minmax(260px,1fr)]">
          <Card aria-label={t('wizard.memory.group')} className="divide-y divide-line [&>*]:px-4 [&>*]:py-5">
            {detail.shown === null ? (
              <div aria-busy={detail.error === null} className="grid gap-3">
                {detail.error === null ? <><Skeleton className="h-28 w-full" /><p>{t('modelDetail.loading')}</p></> : <Note>{fault ?? detail.error}</Note>}
              </div>
            ) : <><ContextControl detail={detail} /><PresetControl detail={detail} /></>}
          </Card>
          <EstimateRail detail={detail} />
        </div>
      </div>
      {saveWords === null ? null : (
        <Note className="mt-4">{saveWords === '' ? t('wizard.memory.saveFailedNone') : t('wizard.memory.saveFailed', { words: saveWords })}</Note>
      )}
      {startFailure === null ? null : <Note className="mt-4">{startFailure}</Note>}
    </StepShell>
  );
}

/** Step five: memory and speed, for the model that was chosen. */
export function MemoryStep({ nav }: { readonly nav: Nav }) {
  const { t } = useI18n();
  const row = useAppState((state) => state.dashboard?.models.models.find((candidate) => candidate.key === nav.modelKey));
  const wait = useWaitLimit(row === undefined);
  if (row === undefined) {
    return (
      <StepShell
        step="memory"
        onGo={nav.go}
        onBack={nav.back}
        primary={{ label: t('wizard.memory.start'), disabled: true, onClick: nav.next, reason: t('wizard.memory.waiting') }}
      >
        <StepHead title={t('wizard.memory.title')} lead={t('wizard.memory.lead')} />
        {wait.expired ? <WaitFailure words="wizard.wait.service" onRetried={wait.again} /> : <Skeleton aria-busy="true" className="h-64 w-full" />}
      </StepShell>
    );
  }
  return <Body key={row.key} row={row} nav={nav} />;
}
