// The approval sidecar (Expert): a second, small model the daemon starts beside the main one. It is
// three catalog keys, `approval_model` (a key that is absent means no sidecar), `approval_preset`
// and `approval_port`. Turning it on only arms the model choice; the key is written when a model is
// chosen, never a model picked for the person.
import { useState } from 'react';

import { useAppState } from '../../../app/AppContext';
import { ModelPicker } from '../../../components/domain/ModelPicker';
import { Switch } from '../../../components/ui/Switch';
import { useI18n } from '../../../i18n/react';
import { usePickerModels } from '../../models/usePicker';
import { describedBy, SetRow, SetSection } from '../layout';
import { NumberRow, TextRow } from '../rows';
import { DEFAULTS, KEYS, LIMITS, text, whole } from '../model';
import { useRunAction, useSetting } from '../useAction';

export const SIDECAR_ID = 'sidecar';

const PRESET_NAME = /^[A-Za-z0-9._-]+$/;

export function Sidecar() {
  const { t } = useI18n();
  const run = useRunAction();
  const settings = useAppState((state) => state.product?.catalog.settings ?? null);
  const picker = usePickerModels('assign');
  const model = settings === null ? null : text(settings, KEYS.approvalModel);
  const preset = settings === null ? null : text(settings, KEYS.approvalPreset);
  const defaultPreset = settings === null ? null : text(settings, KEYS.defaultPreset);
  const [armed, setArmed] = useState(false);
  const chosen = useSetting<string | null>(model, (next) => run({ action: 'save_settings', settings: { [KEYS.approvalModel]: next } }));
  const running = chosen.value !== null || armed;

  return (
    <SetSection id={SIDECAR_ID} title={t('settings.sidecar.title')} meta={KEYS.approvalModel}>
      <SetRow id="sidecar-run" label={t('settings.sidecar.run')} description={t('settings.sidecar.runHint')}>
        <Switch
          ariaLabel={t('settings.sidecar.run')}
          aria-describedby={describedBy('sidecar-run', true, false)}
          checked={running}
          disabled={chosen.busy}
          onCheckedChange={(next) => {
            if (next) setArmed(true);
            else {
              setArmed(false);
              if (chosen.value !== null) void chosen.set(null);
            }
          }}
        />
      </SetRow>
      {running ? (
        <>
          <SetRow id="sidecar-model" label={t('settings.sidecar.model')} description={t('settings.sidecar.modelHint')} message={chosen.message}>
            <ModelPicker
              label={t('settings.sidecar.model')}
              options={picker.options}
              words={picker.words}
              value={chosen.value ?? ''}
              placeholder={t('settings.sidecar.choose')}
              disabled={!picker.loaded || chosen.busy}
              onValueChange={(next) => {
                void chosen.set(next);
              }}
            />
          </SetRow>
          <TextRow
            id="sidecar-preset"
            label={t('settings.sidecar.preset')}
            keyName={KEYS.approvalPreset}
            description={t('settings.sidecar.presetHint', { preset: defaultPreset ?? t('settings.sidecar.presetDefault') })}
            value={preset}
            placeholder={defaultPreset ?? t('settings.sidecar.presetDefault')}
            disabled={chosen.value === null}
            parse={(input) => {
              const trimmed = input.trim();
              if (trimmed === '') return { ok: true, value: null };
              return PRESET_NAME.test(trimmed) ? { ok: true, value: trimmed } : { ok: false, message: t('settings.sidecar.presetChars') };
            }}
            write={(next) => run({ action: 'save_settings', settings: { [KEYS.approvalPreset]: next } })}
          />
          <NumberRow
            id="sidecar-port"
            mono
            label={t('settings.sidecar.port')}
            keyName={KEYS.approvalPort}
            description={t('settings.sidecar.portHint')}
            value={settings === null ? DEFAULTS.approvalPort : (whole(settings, KEYS.approvalPort) ?? DEFAULTS.approvalPort)}
            limits={LIMITS.port}
            write={(next) => run({ action: 'save_settings', settings: { [KEYS.approvalPort]: next } })}
          />
        </>
      ) : null}
    </SetSection>
  );
}
