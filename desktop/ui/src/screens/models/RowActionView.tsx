// The one action of a row, drawn the same in a card and in the list: a status pill where the model
// is in a state, a small button where there is something to press, nothing where there is nothing.
import { useState } from 'react';

import { useAppState, useStore } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { StatusPill } from '../../components/state/StatusPill';
import { useI18n } from '../../i18n/react';
import { finishDraft, strataRefusalOf } from './finishSetup';
import type { ModelItem } from './items';
import { useRunAction } from './jobs';
import { engineOf, type RowAction } from './words';

interface RowActionViewProps {
  readonly item: ModelItem;
  readonly action: RowAction;
  /** A load of this row has been sent and has not ended. */
  readonly busy: boolean;
  readonly onLoad: (item: ModelItem) => void;
  readonly onSetUp: (item: ModelItem) => void;
}

const LOAD_LABEL = { load: 'models.action.load', switch: 'models.action.switch', retry: 'models.action.retry' } as const;

export function RowActionView({ item, action, busy, onLoad, onSetUp }: RowActionViewProps) {
  const i18n = useI18n();
  const { t, dynamic } = i18n;
  switch (action.kind) {
    case 'state':
      return <StatusPill state={action.glyph} label={dynamic(action.label)} progress={action.progress} />;
    case 'set-up':
      return (
        <Button
          size="sm"
          aria-label={t('models.action.named', { action: t('models.action.setUp', { engine: engineOf(item, i18n) }), model: item.name })}
          onClick={() => {
            onSetUp(item);
          }}
        >
          {t('models.action.setUp', { engine: engineOf(item, i18n) })}
        </Button>
      );
    case 'load': {
      const label = dynamic(LOAD_LABEL[action.label]);
      return (
        <Button
          size="sm"
          disabled={action.blocked}
          busy={busy}
          aria-label={t('models.action.named', { action: label, model: item.name })}
          onClick={() => {
            onLoad(item);
          }}
        >
          {label}
        </Button>
      );
    }
    case 'finish':
      return <FinishSetup item={item} />;
    case 'none':
      return null;
  }
}

/** "Finish setup" of a Strata card without its pack: the add again, which prepares the pack. */
function FinishSetup({ item }: { readonly item: ModelItem }) {
  const { t } = useI18n();
  const run = useRunAction();
  const store = useStore();
  const row = useAppState((state) => state.product?.catalog.models.find((model) => model.key === item.key));
  const [busy, setBusy] = useState(false);
  const label = busy ? t('models.action.finishing') : t('models.action.finishSetup');
  const finish = async (): Promise<void> => {
    if (row === undefined || busy) return;
    setBusy(true);
    const outcome = await run({ action: 'register_model', draft: finishDraft(row) });
    setBusy(false);
    const refusal = outcome.ok ? null : strataRefusalOf(outcome.result);
    store.dispatch({
      kind: 'toast',
      toast: outcome.ok
        ? { kind: 'good', title: 'models.finish.done', values: { model: item.name } }
        : {
            kind: 'bad',
            title: 'models.finish.failed',
            description: refusal === null ? 'models.finish.failedWhy' : refusal.reason === 'own_path' ? 'models.addSheet.strata.own_path' : 'models.addSheet.strata.architecture',
            values: { model: item.name, architecture: refusal?.architecture ?? '' },
            ...(refusal === null ? { action: 'openLogs' as const } : {}),
          },
    });
  };
  return (
    <Button
      size="sm"
      busy={busy}
      disabled={row === undefined}
      aria-label={t('models.action.named', { action: t('models.action.finishSetup'), model: item.name })}
      onClick={() => {
        void finish();
      }}
    >
      {label}
    </Button>
  );
}
