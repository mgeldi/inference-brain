// The one action of a row, drawn the same in a card and in the list: a status pill where the model
// is in a state, a small button where there is something to press, nothing where there is nothing.
import { useState } from 'react';

import { useAppState, useStore } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { StatusPill } from '../../components/state/StatusPill';
import { useI18n } from '../../i18n/react';
import type { MessageKey } from '../../i18n';
import { finishDraft, finishFailureOf } from './finishSetup';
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

/** The toast's description for each way a finish fails. */
const FAILURE_WORDS = {
  own_path: 'models.addSheet.strata.own_path',
  architecture: 'models.addSheet.strata.architecture',
  taken: 'models.finish.taken',
  words: 'models.finish.failedWords',
  logs: 'models.finish.failedWhy',
} as const satisfies Record<string, MessageKey>;

/** "Finish setup" of a Strata card without its pack: the add again, which prepares the pack. */
function FinishSetup({ item }: { readonly item: ModelItem }) {
  const { t } = useI18n();
  const run = useRunAction();
  const store = useStore();
  const models = useAppState((state) => state.product?.catalog.models) ?? [];
  const row = models.find((model) => model.key === item.key);
  const [busy, setBusy] = useState(false);
  const label = busy ? t('models.action.finishing') : t('models.action.finishSetup');
  const finish = async (): Promise<void> => {
    if (row === undefined || busy) return;
    setBusy(true);
    const outcome = await run({ action: 'register_model', draft: finishDraft(row) });
    setBusy(false);
    if (outcome.ok) {
      store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'models.finish.done', values: { model: item.name } } });
      return;
    }
    const failure = finishFailureOf(outcome.result, outcome.words);
    const holder = failure.kind === 'taken' ? (models.find((model) => model.key === failure.holder)?.display_name ?? failure.holder) : '';
    store.dispatch({
      kind: 'toast',
      toast: {
        kind: 'bad',
        title: 'models.finish.failed',
        description: FAILURE_WORDS[failure.kind === 'strata' ? failure.reason : failure.kind],
        values: {
          model: item.name,
          architecture: failure.kind === 'strata' ? failure.architecture : '',
          holder,
          reason: failure.kind === 'words' ? failure.words : '',
        },
        ...(failure.kind === 'logs' ? { action: 'openLogs' as const } : {}),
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
