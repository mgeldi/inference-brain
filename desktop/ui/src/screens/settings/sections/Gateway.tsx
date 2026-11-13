// Gateway (Expert): the public port in front of the engines and the three limits of the routed
// switch. Each is a catalog setting. The daemon reads the three limits when it starts, so each says
// "restart needed"; it reads the port each time a launch is built, so that one applies at the next
// start of a model. A port another program holds is refused at the field when it is entered, in the
// window's words (WIN-220), and not saved: the next start would fail on it.
import { useApi, useAppState } from '../../../app/AppContext';
import { useI18n } from '../../../i18n/react';
import { SetSection } from '../layout';
import { NumberRow } from '../rows';
import { DEFAULTS, KEYS, LIMITS, NEXT_START_KEYS, RESTART_KEYS, whole } from '../model';
import { useGateway, useRunAction, type Outcome } from '../useAction';

export const GATEWAY_ID = 'gateway';

/** The port a starter catalog serves on, for a catalog that does not state one. */
const FALLBACK_PORT = 8081;

export function Gateway() {
  const { t } = useI18n();
  const run = useRunAction();
  const gateway = useGateway();
  const settings = useAppState((state) => state.product?.catalog.settings ?? null);
  const read = (key: string, fallback: number): number => (settings === null ? fallback : (whole(settings, key) ?? fallback));
  const save = (key: string) => (next: number) => run({ action: 'save_settings', settings: { [key]: next } });
  const portNow = settings === null ? undefined : whole(settings, KEYS.port);
  const api = useApi();
  // The port the daemon serves on is ours, and so "in use"; any other is probed before it is saved.
  const savePort = async (next: number): Promise<Outcome> => {
    const served = gateway === undefined || gateway === null ? null : gateway.port;
    if (next !== served) {
      const address = gateway === undefined || gateway === null ? '127.0.0.1' : gateway.address;
      const taken = await api.portTaken(next, address).catch(() => false);
      if (taken) return { ok: false, message: t('settings.gateway.portTaken', { port: next }), result: null };
    }
    return save(KEYS.port)(next);
  };
  return (
    <SetSection id={GATEWAY_ID} title={t('settings.gateway.title')} meta={t('settings.gateway.meta')}>
      <NumberRow
        id="gateway-port"
        mono
        label={t('settings.gateway.port')}
        keyName={KEYS.port}
        description={t('settings.gateway.portHint')}
        value={portNow ?? (gateway === undefined || gateway === null ? FALLBACK_PORT : gateway.port)}
        limits={LIMITS.port}
        restartNeeded={RESTART_KEYS.has(KEYS.port)}
        appliesAt={NEXT_START_KEYS.has(KEYS.port) ? 'model-start' : undefined}
        write={savePort}
      />
      <NumberRow
        id="gateway-dwell"
        label={t('settings.gateway.dwell')}
        keyName={KEYS.dwell}
        description={t('settings.gateway.dwellHint')}
        value={read(KEYS.dwell, DEFAULTS.dwellSecs)}
        limits={LIMITS.dwell}
        unit={t('settings.gateway.seconds')}
        restartNeeded={RESTART_KEYS.has(KEYS.dwell)}
        write={save(KEYS.dwell)}
      />
      <NumberRow
        id="gateway-per-minute"
        label={t('settings.gateway.perMinute')}
        keyName={KEYS.perMinute}
        description={t('settings.gateway.perMinuteHint')}
        value={read(KEYS.perMinute, DEFAULTS.perMinute)}
        limits={LIMITS.perMinute}
        restartNeeded={RESTART_KEYS.has(KEYS.perMinute)}
        write={save(KEYS.perMinute)}
      />
      <NumberRow
        id="gateway-max-body"
        label={t('settings.gateway.maxBody')}
        keyName={KEYS.maxBody}
        description={t('settings.gateway.maxBodyHint')}
        value={read(KEYS.maxBody, DEFAULTS.maxBodyMib)}
        limits={LIMITS.maxBody}
        unit={t('settings.gateway.mib')}
        restartNeeded={RESTART_KEYS.has(KEYS.maxBody)}
        write={save(KEYS.maxBody)}
      />
    </SetSection>
  );
}
