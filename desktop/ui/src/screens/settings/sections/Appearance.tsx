// Appearance: the palette and the size the whole window draws at. Both are the window's own
// preferences, kept in `ui.toml` by the shell: the theme lands on the page at once, and the size is
// the webview's zoom — the shell gives the window the factor 90 / 100 / 125 %, so text, spacing and
// controls grow together and the width the page lays out at follows. Nothing restarts, and the next
// window takes the same factor. There is no keyboard shortcut for it in this version.
import type { UiPrefs } from '../../../api';
import { useAppState, useStore } from '../../../app/AppContext';
import { SegmentedControl } from '../../../components/ui/SegmentedControl';
import { useI18n } from '../../../i18n/react';
import { SetRow, SetSection } from '../layout';

/** `Appearance`'s id in the section navigation. */
export const APPEARANCE_ID = 'appearance';

export function Appearance() {
  const { t, format } = useI18n();
  const store = useStore();
  const prefs = useAppState((state) => state.prefs);
  const theme: UiPrefs['theme'] = prefs?.theme ?? 'system';
  const size: UiPrefs['ui_size'] = prefs?.ui_size ?? 'standard';
  return (
    <SetSection id={APPEARANCE_ID} title={t('settings.appearance.title')}>
      <SetRow id="appearance-theme" label={t('settings.appearance.theme')} description={t('settings.appearance.themeHint')}>
        <SegmentedControl
          label={t('settings.appearance.theme')}
          value={theme}
          options={[
            { value: 'light', label: t('workspace.themeLight') },
            { value: 'dark', label: t('workspace.themeDark') },
            { value: 'system', label: t('settings.appearance.themeSystem') },
          ]}
          onValueChange={(next) => {
            void store.setPrefs({ theme: next });
          }}
        />
      </SetRow>
      <SetRow
        id="appearance-size"
        label={t('settings.appearance.size')}
        description={t('settings.appearance.sizeHint')}
        stack
      >
        <SegmentedControl
          label={t('settings.appearance.size')}
          value={size}
          tall
          options={[
            { value: 'compact', label: t('settings.appearance.sizeCompact'), valueText: t('settings.appearance.sizePercent', { value: format.number(90) }) },
            { value: 'standard', label: t('settings.appearance.sizeStandard'), valueText: t('settings.appearance.sizePercent', { value: format.number(100) }) },
            { value: 'large', label: t('settings.appearance.sizeLarge'), valueText: t('settings.appearance.sizePercent', { value: format.number(125) }) },
          ]}
          onValueChange={(next) => {
            void store.setPrefs({ ui_size: next });
          }}
        />
      </SetRow>
    </SetSection>
  );
}
