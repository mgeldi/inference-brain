// The app's own updates in General: the version that runs with "Check now", and the daily look.
import { useState } from 'react';

import { useApi, useAppState, useStore } from '../../../app/AppContext';
import { Button } from '../../../components/ui/Button';
import { useI18n } from '../../../i18n/react';
import { SetRow } from '../layout';
import { SwitchRow } from '../rows';
import type { Outcome, SettingMessage } from '../useAction';

export function AppUpdateRows() {
  const { t } = useI18n();
  const { updates } = useApi();
  const store = useStore();
  const facts = useAppState((state) => state.appUpdate);
  const [looking, setLooking] = useState(false);
  const [failed, setFailed] = useState(false);
  if (updates === undefined || facts === null) return null;

  const look = async (): Promise<void> => {
    setLooking(true);
    setFailed(false);
    try {
      store.dispatch({ kind: 'app-update', facts: await updates.check() });
    } catch {
      setFailed(true);
    }
    setLooking(false);
  };
  const setAutomatic = async (automatic: boolean): Promise<Outcome> => {
    try {
      store.dispatch({ kind: 'app-update', facts: await updates.setAutomatic(automatic) });
      return { ok: true, message: null, result: null };
    } catch {
      return { ok: false, message: null, result: null };
    }
  };
  const answer = (): SettingMessage | null => {
    if (failed) return { tone: 'error', text: t('settings.general.updateFailed') };
    if (facts.newer !== null) return { tone: 'neutral', text: t('appUpdate.title', { version: facts.newer }) };
    if (facts.checked_ms === null) return null;
    return { tone: 'neutral', text: t('settings.general.updateNone') };
  };
  return (
    <>
      <SetRow id="general-version" label={t('settings.general.version')} description={t('settings.general.versionIs', { version: facts.current })} message={answer()}>
        <div className="flex flex-wrap items-center gap-2">
          <Button busy={looking} disabled={looking} onClick={() => void look()}>
            {t('settings.general.updateCheck')}
          </Button>
          {facts.newer === null ? null : (
            <Button
              variant="primary"
              onClick={() => {
                store.dispatch({ kind: 'show-app-update', open: true });
              }}
            >
              {t('appUpdate.card')}
            </Button>
          )}
        </div>
      </SetRow>
      <SwitchRow
        id="general-updates"
        label={t('settings.general.updateAutomatic')}
        description={t('settings.general.updateAutomaticHint')}
        checked={facts.automatic}
        write={setAutomatic}
      />
    </>
  );
}
