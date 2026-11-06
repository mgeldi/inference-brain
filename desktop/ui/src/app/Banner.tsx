// The strip under the top bar when the background service (the daemon) is not answering, or
// answered late: what happened, what stays true, and the way out. A quiet line with its actions,
// never a red card; the live regions say it to a screen reader once.
//
// It does not show while the setup is pending (`setupPending`: the product's catalog file is missing,
// or it holds no model): that is a first run, where no daemon runs by design (the core starts the
// first one with the first model), so the setup page, at any of its steps, must not sit under a
// "lost contact" line about a service that was never there. In the wizard (`inWizard`) a daemon that
// is not there says nothing while none has answered in this window, at any step: the wizard starts it
// with the first model. One that answered and then went, a crash while the model loads, is said.
import { useState } from 'react';

import { Button } from '../components/ui/Button';
import { StateGlyph } from '../components/state/StateGlyph';
import { useI18n } from '../i18n/react';
import { useApi, useAppState, useStore } from './AppContext';
import { bannerOf } from './liveState';

/** The banner of the window, or nothing while the daemon answers. */
export function Banner({ inWizard = false }: { readonly inWizard?: boolean }) {
  const { t } = useI18n();
  const api = useApi();
  const store = useStore();
  const connection = useAppState((state) => state.connection);
  const product = useAppState((state) => state.product);
  const heard = useAppState((state) => state.dashboard !== null);
  const stoppedByUser = useAppState((state) => state.daemonStopped);
  const which = bannerOf(connection, product, { inWizard, heard, stoppedByUser });
  const [attempt, setAttempt] = useState<'idle' | 'busy' | 'failed'>('idle');
  if (which === null) return null;

  const retry = (): void => {
    setAttempt('busy');
    api
      .dashboard()
      .then((dashboard) => {
        setAttempt('idle');
        store.dispatch({ kind: 'dashboard', dashboard });
      })
      .catch(() => {
        setAttempt('failed');
      });
  };
  const gone = which === 'gone';
  return (
    <section
      aria-label={t(gone ? 'banner.goneTitle' : 'banner.lostTitle')}
      className="flex flex-none flex-wrap items-start gap-x-4 gap-y-2 border-b border-line bg-surface px-5 py-3"
    >
      <StateGlyph name={gone ? 'failed' : 'loading'} className="mt-0.5" />
      <div className="min-w-[220px] flex-1">
        <p className="m-0 font-medium text-fg">{t(gone ? 'banner.goneTitle' : 'banner.lostTitle')}</p>
        <p className="m-0 mt-0.5 max-w-[72ch] text-xs leading-[18px] text-fg-2">
          {t(gone ? 'banner.goneBody' : 'banner.lostBody')}
          {attempt === 'failed' ? <span> {t('banner.stillGone')}</span> : null}
        </p>
      </div>
      <div className="flex flex-none items-center gap-1.5">
        {gone ? (
          <Button size="sm" busy={attempt === 'busy'} disabled={attempt === 'busy'} onClick={retry}>
            {attempt === 'busy' ? t('banner.retrying') : t('banner.retry')}
          </Button>
        ) : null}
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            void api.shell.openLogs();
          }}
        >
          {t('banner.openLogs')}
        </Button>
      </div>
    </section>
  );
}
