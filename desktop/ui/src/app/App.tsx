// The app: the store over the API, the language and preferences it holds, the router, and the
// window's furniture. Every screen is a route inside the shell; a screen that is not built yet is a
// placeholder, and the design-system specimen is a route of the fixture build and `vite dev`.
import { Suspense, lazy, useEffect, useLayoutEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { HashRouter, Navigate, Route, Routes } from 'react-router';

import type { IbApi } from '../api';
import { TooltipProvider } from '../components/ui/Tooltip';
import { I18nProvider } from '../i18n/react';
import type { Language } from '../i18n';
import { AppProvider, useAppState } from './AppContext';
import { AppUpdateLayer } from './AppUpdateLayer';
import { CrashLayer } from './CrashLayer';
import { ErrorBoundary } from './ErrorBoundary';
import { languageFor, pseudoRequested, PSEUDO_ALLOWED } from './language';
import { LiveRegions } from './LiveRegions';
import { useAnnouncements, usePauseContract } from './hooks';
import { ModelsScreen } from '../screens/models/ModelsScreen';
import { PAGES, warmPages } from './pages';
import { applyPrefs, pageTarget, watchSystemTheme } from './preferences';
import { HOME } from './routes';
import { Shell } from './Shell';
import { QuitAskDialog } from './QuitAskDialog';
import { StoppingOverlay } from './StoppingOverlay';
import { Toasts } from './Toasts';
import { WizardFrame } from './WizardFrame';
import { Home } from '../screens/home/Home';
import { PreflightProvider } from '../screens/preflight/PreflightProvider';
import { useDownloadContinuation } from '../screens/models/useDownloadContinuation';

// Their code loads apart from the window's first script (`pages.ts`). None of them is the window's first
// paint: a person comes to them from a row, the sidebar or the palette.
const EnergyScreen = PAGES.energy.View;
const Activity = PAGES.activity.View;
const ModelDetail = PAGES.modelDetail.View;
const Settings = PAGES.settings.View;
const EnginesScreen = PAGES.engines.View;
const EngineModelsScreen = PAGES.engineModels.View;
const RolesScreen = PAGES.roles.View;

/** The specimen is a dev page: in a production build this is `null` and its code is not in the bundle. */
const SPECIMEN_ALLOWED = import.meta.env.DEV || import.meta.env.VITE_IB_API === 'fixture';
const Specimen = SPECIMEN_ALLOWED
  ? lazy(async () => {
      const module = await import('../screens/__specimen/Specimen');
      return { default: () => <module.Specimen lang={module.specimenLang(window.location.search)} /> };
    })
  : null;

/**
 * The language the window speaks: the saved preference against the session's (the shell's reading,
 * the tray's), else the webview's languages, or the pseudo-locale.
 */
function useWindowLanguage(): Language {
  const preference = useAppState((state) => state.prefs?.language ?? 'auto');
  const session = useAppState((state) => state.sessionLanguage);
  return languageFor(preference, session === null ? navigator.languages : [session], pseudoRequested(window.location.search, PSEUDO_ALLOWED));
}

/**
 * Holds the window until the preferences are in, then writes them onto the page (theme, contrast,
 * motion, language) before the first paint and gives the components their language.
 */
function Preferences({ children }: { readonly children: ReactNode }) {
  const prefs = useAppState((state) => state.prefs);
  const language = useWindowLanguage();
  useLayoutEffect(() => {
    if (prefs !== null) applyPrefs(prefs, language, pageTarget());
  }, [prefs, language]);
  useEffect(() => {
    if (prefs?.theme !== 'system') return undefined;
    return watchSystemTheme(() => {
      applyPrefs(prefs, language, pageTarget());
    });
  }, [prefs, language]);
  if (prefs === null) return null;
  return <I18nProvider language={language}>{children}</I18nProvider>;
}

/** A page that fails on purpose, so that a spec can see the error boundary work (dev and fixture builds only). */
function Crash(): never {
  throw new Error('a page that fails on purpose');
}

/** The routes, and what belongs to the window as a whole. */
function Routing() {
  // The app's own launch has no screen in its address; a deep link or a reload does.
  const [launchedAtRoot] = useState(() => window.location.hash === '');
  usePauseContract();
  useAnnouncements();
  useDownloadContinuation();
  useEffect(() => {
    document.documentElement.setAttribute('data-app-ready', 'true');
    return warmPages();
  }, []);
  return (
    <>
      <Routes>
        <Route element={<Shell launchedAtRoot={launchedAtRoot} />}>
          <Route index element={<Home />} />
          <Route path="models" element={<ModelsScreen />} />
          <Route
            path="models/:key"
            element={
              <Suspense fallback={null}>
                <ModelDetail />
              </Suspense>
            }
          />
          <Route path="roles" element={<Suspense fallback={null}><RolesScreen /></Suspense>} />
          <Route path="engines/:backend/models" element={<Suspense fallback={null}><EngineModelsScreen /></Suspense>} />
          <Route path="engines" element={<Suspense fallback={null}><EnginesScreen /></Suspense>} />
          <Route path="activity" element={<Activity />} />
          <Route
            path="energy"
            element={
              <Suspense fallback={null}>
                <EnergyScreen />
              </Suspense>
            }
          />
          <Route
            path="settings"
            element={
              <Suspense fallback={null}>
                <Settings />
              </Suspense>
            }
          />
          {SPECIMEN_ALLOWED ? <Route path="__crash" element={<Crash />} /> : null}
          <Route path="*" element={<Navigate to={HOME.path} replace />} />
        </Route>
        <Route path="wizard" element={<WizardFrame />} />
        {Specimen === null ? null : (
          <Route
            path="__specimen"
            element={
              <Suspense fallback={null}>
                <Specimen />
              </Suspense>
            }
          />
        )}
      </Routes>
      <Toasts />
      <CrashLayer />
      <AppUpdateLayer />
      <LiveRegions />
      <StoppingOverlay />
      <QuitAskDialog />
    </>
  );
}

/** The whole window over `api`: the shell's side of every screen. */
export function App({ api }: { readonly api: IbApi }) {
  return (
    <AppProvider api={api}>
      <ErrorBoundary fatal>
        <Preferences>
          <TooltipProvider>
            <HashRouter>
              <PreflightProvider>
                <Routing />
              </PreflightProvider>
            </HashRouter>
          </TooltipProvider>
        </Preferences>
      </ErrorBoundary>
    </AppProvider>
  );
}
