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
import { CrashLayer } from './CrashLayer';
import { ErrorBoundary } from './ErrorBoundary';
import { languageFor, pseudoRequested, PSEUDO_ALLOWED } from './language';
import { LiveRegions } from './LiveRegions';
import { useAnnouncements, usePauseContract } from './hooks';
import { ModelsScreen } from '../screens/models/ModelsScreen';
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

/** The cost history is an Advanced page with its own charts: its code loads when the page is first opened,
 * which keeps the window's first paint inside the initial-JavaScript budget (tools/audit-config.json). */
const EnergyScreen = lazy(async () => {
  const module = await import('../screens/energy/EnergyScreen');
  return { default: module.EnergyScreen };
});

/** Activity is the same case: its time charts are uPlot, and uPlot and its CSS live only in the
 * Activity chunk, so the window's first paint pays for them (budget: `tools/audit-config.json`). */
const Activity = lazy(async () => {
  const module = await import('../screens/activity/Activity');
  return { default: module.Activity };
});

/** The model page is the same case: the Expert view, the context probe and the preview are its own code,
 * and they load when a row is opened. The page is never the window's first paint (a person comes to it
 * from a row), and the budget of `tools/audit-config.json` is what the first paint is measured against. */
const ModelDetail = lazy(async () => {
  const module = await import('../screens/model-detail/ModelDetail');
  return { default: module.ModelDetail };
});

/** Settings is the same case: eleven sections and their dialogs — the catalog export, the doctor, the
 * credential table, the API examples — are the largest screen of the app, and nobody lands on it in the
 * first paint (the sidebar and the palette open it). Its code, and the Appearance and Energy rows that
 * live inside it, load when the page is first opened (budget: `tools/audit-config.json`). */
const Settings = lazy(async () => {
  const module = await import('../screens/settings/Settings');
  return { default: module.Settings };
});

/** Engines is the same case: the engine list, the install progress, the adopt dialog and the compute
 * rows are its own code, and a person comes to it from the sidebar or the palette, never as the
 * window's first paint (budget: `tools/audit-config.json`). */
const EnginesScreen = lazy(async () => {
  const module = await import('../screens/engines/EnginesScreen');
  return { default: module.EnginesScreen };
});

const EngineModelsScreen = lazy(async () => {
  const module = await import('../screens/engines/EngineModelsScreen');
  return { default: module.EngineModelsScreen };
});

/** Roles is the same case: the role table, its model pickers and the usage figures load when the page
 * is first opened (budget: `tools/audit-config.json`). */
const RolesScreen = lazy(async () => {
  const module = await import('../screens/roles/RolesScreen');
  return { default: module.RolesScreen };
});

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
