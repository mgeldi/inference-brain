// General: the language of the window (its own preference, kept in ui.toml by the shell; the look
// of the window is next door, under Appearance), whether the app starts at login (one setting,
// `app.toml`'s, the same one the tray writes) and whether an idle daemon loads the last model at
// once (a catalog setting the daemon reads when it starts). Then the three defaults
// (`DefaultModels.tsx`: the default model, the fallback model, the models folder). The last row
// writes the portable model list (`CatalogExport.tsx`); after it stand the updates of the app (`AppUpdates.tsx`).
import type { UiPrefs } from '../../../api';
import { useAppState, useStore } from '../../../app/AppContext';
import { issueKey, refusalKey, whereKey } from '../../../app/autostartWords';
import { ManualStartNote } from '../../../components/domain/ManualStartNote';
import { Note } from '../../../components/ui/Note';
import { Select } from '../../../components/ui/Select';
import { useI18n } from '../../../i18n/react';
import { copyText } from '../../../lib/copyText';
import { SetRow, SetSection } from '../layout';
import { SwitchRow } from '../rows';
import { DEFAULTS, KEYS, RESTART_KEYS, flag } from '../model';
import { type Outcome, useRunAction } from '../useAction';
import { AppUpdateRows } from './AppUpdates';
import { CatalogExport } from './CatalogExport';
import { DefaultModelRow, FallbackModelRow, ModelsFolderRow } from './DefaultModels';

/** `General`'s id in the section navigation. */
export const GENERAL_ID = 'general';

export function General() {
  const { t } = useI18n();
  const store = useStore();
  const prefs = useAppState((state) => state.prefs);
  const autostart = useAppState((state) => state.product?.autostart_enabled ?? false);
  const run = useRunAction();
  const issue = useAppState((state) => state.product?.autostart_issue ?? null);
  const manual = useAppState((state) => state.product?.autostart_manual ?? null);
  // A refusal of the login entry is told in the window's words: the shell's own sentence names a
  // file, and it is in the logs. A file the product did not make and a build folder have a sentence
  // of their own; any other failure says that it failed and where the details are.
  const writeAutostart = async (enabled: boolean): Promise<Outcome> => {
    const outcome = await run({ action: 'set_autostart', enabled });
    if (outcome.ok) return outcome;
    const key = refusalKey(outcome.shell);
    return { ...outcome, message: t(key ?? 'settings.general.autostartFailed') };
  };
  const expert = prefs?.mode === 'expert';
  const loadLast = useAppState((state) => flag(state.product?.catalog.settings ?? {}, KEYS.loadLast) ?? DEFAULTS.loadLast);
  const language: UiPrefs['language'] = prefs?.language ?? 'auto';
  return (
    <SetSection id={GENERAL_ID} title={t('settings.general.title')}>
      <SetRow id="general-language" label={t('settings.general.language')} description={t('settings.general.languageHint')}>
        <Select
          label={t('settings.general.language')}
          value={language}
          entries={[
            { value: 'auto', label: t('workspace.languageAuto') },
            { value: 'en', label: t('workspace.languageEn') },
            { value: 'de', label: t('workspace.languageDe') },
          ]}
          onValueChange={(next) => {
            if (next === 'auto' || next === 'en' || next === 'de') void store.setPrefs({ language: next });
          }}
        />
      </SetRow>
      <SwitchRow
        id="general-autostart"
        label={t('settings.general.autostart')}
        description={t('settings.general.autostartHint')}
        checked={autostart}
        note={
          issue === null && manual === null ? undefined : (
            <>
              {issue === null ? null : <Note>{t(issueKey(issue))}</Note>}
              {manual === null ? null : (
                <ManualStartNote
                  lead={t('settings.general.manualLead')}
                  body={t('settings.general.manualBody', { where: t(whereKey(manual.list)) })}
                  line={manual.line}
                  copyLabel={t('settings.general.manualCopy')}
                  copiedLabel={t('a11y.copied')}
                  onCopy={copyText}
                />
              )}
            </>
          )
        }
        write={writeAutostart}
      />
      <SwitchRow
        id="general-load-last"
        label={t('settings.general.loadLast')}
        keyName={expert ? KEYS.loadLast : undefined}
        description={t('settings.general.loadLastHint')}
        checked={loadLast}
        restartNeeded={RESTART_KEYS.has(KEYS.loadLast)}
        write={(next) => run({ action: 'save_settings', settings: { [KEYS.loadLast]: next } })}
      />
      <DefaultModelRow />
      <FallbackModelRow />
      <ModelsFolderRow />
      <CatalogExport />
      <AppUpdateRows />
    </SetSection>
  );
}

