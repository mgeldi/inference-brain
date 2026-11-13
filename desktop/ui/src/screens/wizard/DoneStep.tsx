// Step seven: ready. The three values an app needs, the way to try them, and what the setup did on
// the way out: the app now starts with the computer (the mockup's default, written now, and said where
// the person sees it, or said not to have worked). The values are the start page's own pieces: the key is masked, copied by the
// shell and shown for thirty seconds on request; this file never holds it.
import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router';

import type { ProductSnapshot } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { whereKey } from '../../app/autostartWords';
import { describeLive, liveStateOf, modelOnGpu } from '../../app/liveState';
import { HOME } from '../../app/routes';
import { KeyValueRow } from '../../components/domain/KeyValueRow';
import { ManualStartNote } from '../../components/domain/ManualStartNote';
import { TokenField } from '../../components/domain/TokenField';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Card } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { copyText } from '../../lib/copyText';
import { MASK_BULLET } from '../../lib/symbols';
import { useRunner } from '../engines/jobs';
import { addressOf } from '../home/homeData';
import { QuickTest } from '../home/QuickTest';
import { useGateway } from '../home/useHomeData';
import type { Nav } from './nav';
import { type AutostartNote, type Asked, needsWrite, noteOf } from './autostart';
import { displacedSetup } from './displaced';
import { StepHead, StepShell } from './StepShell';
import { PriceCard } from './PriceCard';

/** How many bullets stand for the key: a constant, so that the mask says nothing about the value. */
const MASK_LENGTH = 24;

/**
 * "Start at login" at the end of the setup. The snapshot says "on" only while the setting is on and
 * the product's own entry is in place, so the step claims it from there. The first run takes the
 * default once (the write is asked for when the setting is off), and an entry that is missing is
 * written; the step then says what became of it. A setting a person turned off is not turned on by a
 * second visit, and a file the product did not make, or a build folder, is said and left alone
 * (`autostart.ts`).
 */
function useAutostart(product: ProductSnapshot, firstRun: boolean): AutostartNote {
  const runner = useRunner();
  const [asked, setAsked] = useState<Asked | null>(null);
  const started = useRef(false);
  const { run } = runner;
  const write = needsWrite(product, firstRun);
  useEffect(() => {
    if (started.current || !write) return;
    started.current = true;
    void run({ action: 'set_autostart', enabled: true }).then((outcome) => {
      setAsked(outcome.ok ? { ok: true } : { ok: false, shell: outcome.shell });
    });
  }, [run, write]);
  return noteOf(product, firstRun, asked);
}

/** Step seven: done. */
export function DoneStep({ product, nav }: { readonly product: ProductSnapshot; readonly nav: Nav }) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const store = useStore();
  const navigate = useNavigate();
  const dashboard = useAppState((state) => state.dashboard);
  const connection = useAppState((state) => state.connection);
  const gateway = useGateway();
  const firstRun = useAppState((state) => state.prefs?.wizard_done !== true);
  const autostart = useAutostart(product, firstRun);
  const live = liveStateOf({ connection, dashboard, product });
  const row = dashboard?.models.models.find((candidate) => candidate.key === live.model?.key);
  const words = describeLive(live, i18n);
  const ready = live.kind === 'ready' && live.model !== null;
  const onGpu = dashboard !== null && modelOnGpu(dashboard);
  // WIN-221: a request of an app can switch the port to another model while the setup's own first
  // start loads. The step then names the model it set up and says it was stopped, never only
  // "<other model> is running" as if that were the one set up.
  const setUp = displacedSetup(dashboard?.models.models ?? [], nav.modelKey, live.model?.key ?? null);
  const title =
    setUp !== null
      ? t('wizard.done.displaced', { model: setUp, other: words.name })
      : ready
        ? t(onGpu ? 'wizard.done.readyGpu' : 'wizard.done.ready', { model: words.name })
        : t('wizard.done.other', { model: words.name, state: words.state });
  const system = t(product.hardware.os === 'windows' ? 'wizard.done.systemWindows' : 'wizard.done.systemOther');
  const copied = t('a11y.copied');
  return (
    <StepShell
      step="done"
      onGo={nav.go}
      onBack={nav.back}
      primary={{
        label: t('wizard.done.finish'),
        arrow: false,
        onClick: () => {
          void store.setPrefs({ wizard_done: true });
          void navigate(HOME.path, { replace: true });
        },
      }}
    >
      <StepHead title={title} lead={t('wizard.done.lead')} glyph={<StateGlyph name={live.glyph} size={24} />} />
      <Card aria-label={t('wizard.done.group')}>
        {gateway === null ? null : (
          <KeyValueRow label={t('home.connect.address')} value={addressOf(gateway)} copyLabel={t('home.connect.copyAddress')} copiedLabel={copied} onCopy={copyText} />
        )}
        {live.model === null ? null : (
          <KeyValueRow
            label={t('home.connect.model')}
            value={row === undefined || row.alias === '' ? live.model.key : row.alias}
            copyLabel={t('home.connect.copyModel')}
            copiedLabel={copied}
            onCopy={copyText}
          />
        )}
        {gateway?.auth === 'off' ? null : (
          <TokenField
            label={t('home.connect.key')}
            mask={MASK_BULLET.repeat(MASK_LENGTH)}
            onReveal={async () => (await api.token.reveal()).value}
            onCopy={() => api.token.copy()}
            showLabel={t('home.connect.showKey')}
            hideLabel={t('home.connect.hideKey')}
            copyLabel={t('home.connect.copyKey')}
            copiedLabel={copied}
          />
        )}
        {ready ? <QuickTest key={live.model.key} model={live.model.key} speedNotReported={(dashboard?.status.request_telemetry.gap ?? null) !== null} /> : null}
      </Card>
      {ready ? null : <Note className="mt-4">{t('wizard.done.notReady')}</Note>}
      <PriceCard />
      {autostart.kind === 'manual' ? (
        <ManualStartNote
          className="mt-4"
          lead={t('wizard.done.manualLead')}
          body={t('wizard.done.manualBody', { where: t(whereKey(autostart.manual.list)) })}
          line={autostart.manual.line}
          copyLabel={t('settings.general.manualCopy')}
          copiedLabel={copied}
          onCopy={copyText}
        />
      ) : null}
      {autostart.kind === 'none' || autostart.kind === 'manual' ? null : (
        <Note className="mt-4" lead={autostart.kind === 'on' ? t('wizard.done.autostartLead', { system }) : undefined}>
          {autostart.kind === 'on'
            ? t('wizard.done.autostartBody')
            : autostart.kind === 'pending'
              ? t('wizard.done.autostartPending', { system })
              : autostart.kind === 'failed'
                ? t('wizard.done.autostartFailed', { system })
                : t(autostart.key)}
        </Note>
      )}
    </StepShell>
  );
}
