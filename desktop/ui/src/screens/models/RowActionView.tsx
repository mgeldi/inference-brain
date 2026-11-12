// The one action of a row, drawn the same in a card and in the list: a status pill where the model
// is in a state, a small button where there is something to press, nothing where there is nothing.
import { Button } from '../../components/ui/Button';
import { StatusPill } from '../../components/state/StatusPill';
import { useI18n } from '../../i18n/react';
import type { ModelItem } from './items';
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
    case 'none':
      return null;
  }
}
