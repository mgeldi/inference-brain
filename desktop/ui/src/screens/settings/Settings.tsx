// Settings: the sections of the app's configuration, in the order the mockup draws them. Simple
// shows the everyday ones; Expert adds the gateway, the approval sidecar and the hooks. The
// Simple / Expert switch is the app's one choice (ui.toml), the same one the workspace menu sets.
import { Archive, ArrowUpRight, Braces, KeyRound, Link, Lock, Monitor, Moon, PlugZap, Server, ShieldCheck, Sun } from 'lucide-react';

import { useEffect } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { useAppState, useStore } from '../../app/AppContext';
import { askedSection } from '../../app/paletteItems';
import { Note } from '../../components/ui/Note';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../components/ui/Tabs';
import { useI18n } from '../../i18n/react';
import { useScrollSpy } from '../../lib/useScrollSpy';
import { SubNav, type NavEntry } from './layout';
import { Api, API_ID } from './sections/Api';
import { Appearance, APPEARANCE_ID } from './sections/Appearance';
import { Connection, CONNECTION_ID } from './sections/Connection';
import { Credentials, CREDENTIALS_ID } from './sections/Credentials';
import { Diagnostics, DIAGNOSTICS_ID } from './sections/Diagnostics';
import { Energy, ENERGY_ID } from './sections/Energy';
import { General, GENERAL_ID } from './sections/General';
import { Gateway, GATEWAY_ID } from './sections/Gateway';
import { Hooks, HOOKS_ID } from './sections/Hooks';
import { Lending, LENDING_ID } from './sections/Lending';
import { Sidecar, SIDECAR_ID } from './sections/Sidecar';
import { Sleep, SLEEP_ID } from './sections/Sleep';

const SIMPLE: readonly NavEntry[] = [
  { id: GENERAL_ID, label: 'settings.nav.general', icon: Monitor },
  { id: APPEARANCE_ID, label: 'settings.nav.appearance', icon: Sun },
  { id: CONNECTION_ID, label: 'settings.nav.connection', icon: KeyRound },
  { id: SLEEP_ID, label: 'settings.nav.sleep', icon: Moon },
  { id: LENDING_ID, label: 'settings.nav.lending', icon: ArrowUpRight },
  { id: ENERGY_ID, label: 'settings.nav.energy', icon: PlugZap },
  { id: CREDENTIALS_ID, label: 'settings.nav.credentials', icon: Lock },
  { id: API_ID, label: 'settings.nav.api', icon: Braces },
  { id: DIAGNOSTICS_ID, label: 'settings.nav.diagnostics', icon: Archive },
];

const EXPERT: readonly NavEntry[] = [
  { id: GATEWAY_ID, label: 'settings.nav.gateway', icon: Server },
  { id: SIDECAR_ID, label: 'settings.nav.sidecar', icon: ShieldCheck },
  { id: HOOKS_ID, label: 'settings.nav.hooks', icon: Link },
];

export function Settings() {
  const { t } = useI18n();
  const store = useStore();
  const mode = useAppState((state) => state.prefs?.mode ?? 'simple');
  const catalogMissing = useAppState((state) => state.product?.catalog_state.state === 'missing');
  const expert = mode === 'expert';
  const entries = expert ? [...SIMPLE, ...EXPERT] : SIMPLE;
  const { active, go } = useScrollSpy(entries.map((entry) => entry.id));
  // The palette opens a section by name: an Expert one switches the page to Expert first, and the
  // ask is taken back once the section is in view.
  const location = useLocation();
  const navigate = useNavigate();
  const asked = askedSection(location.state);
  const needsExpert = asked !== null && !expert && EXPERT.some((entry) => entry.id === asked);
  useEffect(() => {
    if (asked === null) return;
    if (needsExpert) {
      void store.setPrefs({ mode: 'expert' });
      return;
    }
    go(asked);
    void navigate(location.pathname, { replace: true, state: null });
  }, [asked, needsExpert, go, store, navigate, location.pathname]);
  return (
    <div className="@container ib-page-frame pt-(--ib-content-pad-top) pb-12">
      <Tabs
        value={mode}
        onValueChange={(next) => {
          if (next === 'simple' || next === 'expert') void store.setPrefs({ mode: next });
        }}
      >
        {/* The head is one row: the title at the left, the Simple / Expert tabs at the right on the page's hairline. */}
        <div className="-mt-1 mb-5 flex flex-wrap items-center justify-between gap-x-6 border-b border-line">
          <h1 className="m-0 text-xl leading-9 font-semibold">{t('settings.title')}</h1>
          <TabsList aria-label={t('settings.mode.label')} flush className="-mr-2.5 border-b-0">
            <TabsTrigger value="simple">{t('settings.mode.simple')}</TabsTrigger>
            <TabsTrigger value="expert">{t('settings.mode.expert')}</TabsTrigger>
          </TabsList>
        </div>
        <TabsContent value={mode} tabIndex={-1} className="outline-none">
          {catalogMissing ? <Note className="mb-4">{t('settings.noCatalog')}</Note> : null}
          <div className="ib-settings-columns flex flex-col gap-6 @min-[720px]:grid @min-[720px]:grid-cols-[200px_minmax(0,760px)] @min-[720px]:items-start @min-[720px]:gap-10">
            <SubNav
              groups={expert ? [{ entries: SIMPLE }, { heading: 'settings.nav.expert', entries: EXPERT }] : [{ entries: SIMPLE }]}
              active={active}
              onGo={go}
            />
            <div className="grid min-w-0 gap-8">
              <General />
              <Appearance />
              <Connection />
              <Sleep />
              <Lending />
              <Energy />
              <Credentials />
              <Api />
              <Diagnostics />
              {expert ? (
                <>
                  <Gateway />
                  <Sidecar />
                  <Hooks />
                </>
              ) : null}
            </div>
          </div>
        </TabsContent>
      </Tabs>
    </div>
  );
}
