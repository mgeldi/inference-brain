// The Simple / Expert switch: the one global choice of the app (`ui.toml`), the same one the
// workspace menu and Settings set. The line to its right says what the page's own settings apply to.
import { Pin } from 'lucide-react';
import { memo } from 'react';

import { useAppState, useStore } from '../../app/AppContext';
import { Icon } from '../../components/ui/Icon';
import { TabsList, TabsTrigger } from '../../components/ui/Tabs';
import { useI18n } from '../../i18n/react';

export function useMode(): 'simple' | 'expert' {
  return useAppState((state) => state.prefs?.mode ?? 'simple');
}

/** Sets the global preference; the tabs below read it back. */
export function useSetMode(): (mode: string) => void {
  const store = useStore();
  return (next) => {
    if (next === 'simple' || next === 'expert') void store.setPrefs({ mode: next });
  };
}

/** The tabs row. It sits inside a `Tabs` root whose value is the mode. */
export const ModeTabs = memo(function ModeTabs() {
  const { t } = useI18n();
  return (
    <div className="mb-5 flex items-end gap-3 border-b border-line">
      <TabsList aria-label={t('modelDetail.mode.label')} flush className="-mb-px border-b-0">
        <TabsTrigger value="simple">{t('modelDetail.mode.simple')}</TabsTrigger>
        <TabsTrigger value="expert">{t('modelDetail.mode.expert')}</TabsTrigger>
      </TabsList>
      <span className="ml-auto flex items-center gap-1.5 pb-2 text-xs text-fg-3">
        <Icon icon={Pin} size={14} />
        {t('modelDetail.scope')}
      </span>
    </div>
  );
});
