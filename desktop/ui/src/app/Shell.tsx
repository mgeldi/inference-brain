// The window around every screen: the sidebar on the ground, and the inset panel with the top bar,
// the banner for a daemon that does not answer, and the screen. Around both sit the things that
// belong to the whole window and have no place of their own: the palette, the toasts, the live
// regions and the "Stopping" state of a quit. The palette is a chunk of its own, loaded the first
// time it opens and kept after that: it is no part of the first paint, which keeps the window's
// start inside the initial-JavaScript budget (`tools/audit-config.json`), as the crash dialog is.
import { Suspense, lazy, useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { NavigationType, Outlet, useLocation, useNavigationType } from 'react-router';

import { useI18n } from '../i18n/react';
import { Banner } from './Banner';
import { ErrorBoundary } from './ErrorBoundary';
import { useFirstRun, useShortcuts } from './hooks';
import { PaletteContext, type PaletteControl } from './PaletteContext';
import { Sidebar } from './Sidebar';
import { TopBar } from './TopBar';

const Palette = lazy(async () => {
  const module = await import('./Palette');
  return { default: module.Palette };
});

/** The shell of every screen but the wizard. `launchedAtRoot` is whether the window opened at the bare address. */
export function Shell({ launchedAtRoot }: { readonly launchedAtRoot: boolean }) {
  const { t } = useI18n();
  const { key, pathname } = useLocation();
  const navigationType = useNavigationType();
  const main = useRef<HTMLElement>(null);
  const scrollPositions = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const element = main.current;
    if (element !== null) element.scrollTop = navigationType === NavigationType.Pop ? scrollPositions.current.get(key) ?? 0 : 0;
  }, [key, navigationType]);
  const [open, setOpen] = useState(false);
  // Once opened, the palette stays mounted, so that closing it plays its exit and keeps its state.
  const [wanted, setWanted] = useState(false);
  const opener = useRef<HTMLElement | null>(null);
  const openPalette = useCallback((from?: HTMLElement | null): void => {
    const active = document.activeElement;
    opener.current = from ?? (active instanceof HTMLElement ? active : null);
    setWanted(true);
    setOpen(true);
  }, []);
  const control = useMemo<PaletteControl>(() => ({ open: openPalette }), [openPalette]);
  useShortcuts(openPalette);
  useFirstRun(launchedAtRoot);

  return (
    <PaletteContext.Provider value={control}>
      <div className="grid h-screen grid-cols-[var(--ib-sidebar-w)_minmax(0,1fr)]">
        <a
          href="#main"
          className="sr-only focus-visible:not-sr-only focus-visible:fixed focus-visible:top-3 focus-visible:left-3 focus-visible:z-(--ib-z-tooltip) focus-visible:rounded-md focus-visible:bg-surface-2 focus-visible:px-3 focus-visible:py-1.5 focus-visible:shadow-pop"
          onClick={(event) => {
            event.preventDefault();
            document.getElementById('main')?.focus();
          }}
        >
          {t('nav.skip')}
        </a>
        <Sidebar />
        <div className="relative m-(--ib-panel-inset) ml-0 flex min-h-0 min-w-0 flex-col overflow-hidden rounded-xl border border-line bg-panel">
          <TopBar />
          <Banner />
          {/* `relative`, so that a positioned element of a screen (visually hidden words, a slider's range) is contained by this area. Contained by the panel instead, it sticks out below the panel and gives the panel a scroll range of its own: a section jump or a focus then shifts the whole panel, top bar included, out of the window. */}
          <main id="main" ref={main} tabIndex={-1} onScroll={(event) => scrollPositions.current.set(key, event.currentTarget.scrollTop)} className="@container/page relative min-h-0 flex-1 overflow-auto outline-none">
            <ErrorBoundary resetKey={pathname}>
              <Outlet />
            </ErrorBoundary>
          </main>
        </div>
      </div>
      {wanted ? (
        <Suspense fallback={null}>
          <Palette open={open} onOpenChange={setOpen} opener={opener} />
        </Suspense>
      ) : null}
    </PaletteContext.Provider>
  );
}
