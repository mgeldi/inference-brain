// "Version X" and its Update button above the memory card of the sidebar: there only while a newer version
// is, and in the rail as its icon.
import { CircleArrowUp } from 'lucide-react';

import { Button, IconButton } from '../components/ui/Button';
import { Tooltip } from '../components/ui/Tooltip';
import { useI18n } from '../i18n/react';
import { useAppState, useStore } from './AppContext';
import { useRail } from './useRail';

export function AppUpdateCard() {
  const { t } = useI18n();
  const store = useStore();
  const rail = useRail();
  const newer = useAppState((state) => state.appUpdate?.newer ?? null);
  if (newer === null) return null;
  const label = t('appUpdate.title', { version: newer });
  const show = (): void => {
    store.dispatch({ kind: 'show-app-update', open: true });
  };
  if (rail) {
    return (
      <Tooltip content={label} side="right">
        <IconButton icon={CircleArrowUp} label={label} tip={false} onClick={show} className="mx-auto" />
      </Tooltip>
    );
  }
  return (
    <div className="flex items-center justify-between gap-2 rounded-lg border border-line bg-surface py-1.5 pr-1.5 pl-3 text-xs shadow-hi">
      <span className="min-w-0 truncate font-medium">{t('appUpdate.short', { version: newer })}</span>
      <Button size="sm" onClick={show}>
        {t('appUpdate.card')}
      </Button>
    </div>
  );
}
