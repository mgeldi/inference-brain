// The frame of the setup wizard: no sidebar (the setup is a task of its own), a top bar with the
// product and "Setup", and a way to put it off. The steps are the wizard's own (`screens/wizard`).
import { Suspense, lazy } from 'react';
import { useNavigate } from 'react-router';

import { Button } from '../components/ui/Button';
import { InkMark } from '../components/ui/InkMark';
import { PlainPill } from '../components/ui/Tag';
import { SLASH_SEPARATOR } from '../lib/symbols';
import { useI18n } from '../i18n/react';
import { BRAND_NAME } from './brand';
import { useStore } from './AppContext';
import { Banner } from './Banner';
import { HOME } from './routes';

/** The steps are the same case as the lazy screens of `App.tsx`: the window's first paint is the shell,
 * and the wizard's own code (about 42 KiB gzip, with the code only it and the model page share) loads when
 * `/wizard` opens, which keeps the first paint inside the initial-JavaScript budget (`tools/audit-config.json`). */
const Wizard = lazy(async () => {
  const module = await import('../screens/wizard/Wizard');
  return { default: module.Wizard };
});

const SAMPLE_DATA = import.meta.env.VITE_IB_API === 'fixture';

/** The wizard's window. */
export function WizardFrame() {
  const { t } = useI18n();
  const store = useStore();
  const navigate = useNavigate();
  return (
    <div className="h-screen p-(--ib-panel-inset)">
      <div className="flex h-full min-h-0 flex-col overflow-hidden rounded-xl border border-line bg-panel">
        <header className="flex h-(--ib-topbar-h) flex-none items-center gap-2.5 border-b border-line pr-4 pl-5">
          <nav aria-label={t('nav.breadcrumb')} className="min-w-0">
            <ol className="m-0 flex list-none items-center gap-2 p-0 font-medium text-fg-2">
              <li className="flex items-center gap-2">
                <InkMark />
                <span className="text-fg">{BRAND_NAME}</span>
              </li>
              <li aria-hidden="true" className="text-fg-3">
                {SLASH_SEPARATOR}
              </li>
              <li aria-current="page">{t('nav.setup')}</li>
            </ol>
          </nav>
          <div className="ml-auto flex items-center gap-2">
            {SAMPLE_DATA ? (
              <PlainPill title={t('topbar.sampleDataTitle')} className="max-[639px]:hidden">
                {t('topbar.sampleData')}
              </PlainPill>
            ) : null}
            <Button
              variant="ghost"
              onClick={() => {
                void store.setPrefs({ wizard_done: true });
                void navigate(HOME.path, { replace: true });
              }}
            >
              {t('topbar.later')}
            </Button>
          </div>
        </header>
        <Banner inWizard />
        <main id="main" className="min-h-0 flex-1 overflow-hidden">
          <Suspense fallback={null}>
            <Wizard />
          </Suspense>
        </main>
      </div>
    </div>
  );
}
