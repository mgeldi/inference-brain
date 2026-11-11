// The window around every screen: the sidebar on the ground, and the inset panel with the top bar,
// the banner for a daemon that does not answer, and the screen. Around both sit the things that
// belong to the whole window and have no place of their own: the palette, the toasts, the live
// regions and the "Stopping" state of a quit.
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { NavigationType, Outlet, useLocation, useNavigationType } from 'react-router';

import { useI18n } from '../i18n/react';
import { Banner } from './Banner';
import { ErrorBoundary } from './ErrorBoundary';
import { useFirstRun, useShortcuts } from './hooks';
import { Palette } from './Palette';
import { PaletteContext, type PaletteControl } from './PaletteContext';
import { Sidebar } from './Sidebar';
import { TopBar } from './TopBar';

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
  const opener = useRef<HTMLElement | null>(null);
  const openPalette = useCallback((from?: HTMLElement | null): void => {
    const active = document.activeElement;
    opener.current = from ?? (active instanceof HTMLElement ? active : null);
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
          <main id="main" ref={main} tabIndex={-1} onScroll={(event) => scrollPositions.current.set(key, event.currentTarget.scrollTop)} className="@container/page min-h-0 flex-1 overflow-auto outline-none">
            <ErrorBoundary resetKey={pathname}>
              <Outlet />
            </ErrorBoundary>
          </main>
        </div>
      </div>
      <Palette open={open} onOpenChange={setOpen} opener={opener} />
    </PaletteContext.Provider>
  );
}
