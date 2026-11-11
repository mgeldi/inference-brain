// The window's behaviours that have no picture: keys, announcements, the first-launch redirect and
// the pause contract. Each is one effect; the shell and the wizard frame call the ones they need.
import { useEffect, useMemo, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { useI18n } from '../i18n/react';
import { useAppState, useStore } from './AppContext';
import { keysAreCaptured, stepChord, type ChordState } from './chords';
import { canDecide, firstRunTarget } from './firstRun';
import { describeLive, liveStateOf } from './liveState';
import { PauseController } from './pause';
import { pageOf } from './routes';

/**
 * Ctrl K opens the palette from anywhere, even from a field; `G` then `H` or `M` goes to a page.
 * The listener is attached once and reads the latest `navigate` and `openPalette` from a ref: a
 * page change must not drop a chord that is half typed.
 */
export function useShortcuts(openPalette: () => void): void {
  const navigate = useNavigate();
  const latest = useRef({ navigate, openPalette });
  useEffect(() => {
    latest.current = { navigate, openPalette };
  });
  useEffect(() => {
    let chord: ChordState = null;
    const onKey = (event: KeyboardEvent): void => {
      if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        latest.current.openPalette();
        return;
      }
      const step = stepChord(chord, {
        key: event.key,
        ctrl: event.ctrlKey,
        meta: event.metaKey,
        alt: event.altKey,
        captured: keysAreCaptured(event.target),
        at: event.timeStamp,
      });
      chord = step.state;
      if (step.go !== null) void latest.current.navigate(step.go);
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
    };
  }, []);
}

/** Says the page's name when the screen changes, and the state when it does. */
export function useAnnouncements(): void {
  const i18n = useI18n();
  const store = useStore();
  const { pathname } = useLocation();
  const connection = useAppState((state) => state.connection);
  const dashboard = useAppState((state) => state.dashboard);
  const product = useAppState((state) => state.product);
  const live = useMemo(() => liveStateOf({ connection, dashboard, product }), [connection, dashboard, product]);
  const { name, state } = describeLive(live, i18n);
  const page = i18n.dynamic(pageOf(pathname).title);
  const lastPath = useRef(pathname);
  const lastKind = useRef(live.kind);

  useEffect(() => {
    if (lastPath.current === pathname) return;
    lastPath.current = pathname;
    store.dispatch({ kind: 'announce', politeness: 'polite', text: i18n.t('a11y.routeChanged', { page }) });
    // Only a change of page is announced here, not a change of language.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathname]);

  useEffect(() => {
    if (lastKind.current === live.kind) return;
    lastKind.current = live.kind;
    const failed = live.kind === 'failed' || live.kind === 'gone';
    if (!failed) store.dispatch({ kind: 'announce', politeness: 'assertive', text: '' });
    store.dispatch({
      kind: 'announce',
      politeness: failed ? 'assertive' : 'polite',
      text: i18n.t('a11y.stateChanged', { model: name, state }),
    });
    // Only a change of state is announced here, not a change of language.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [live.kind]);
}

/** The first launch: once enough is known, a window that has nothing set up goes to the wizard. */
export function useFirstRun(launchedAtRoot: boolean): void {
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const prefs = useAppState((state) => state.prefs);
  const product = useAppState((state) => state.product);
  const connection = useAppState((state) => state.connection);
  const modelCount = useAppState((state) => state.dashboard?.models.models.length ?? 0);
  const decided = useRef(false);
  useEffect(() => {
    if (decided.current) return;
    const input = { launchedAtRoot, pathname, prefs, product, modelCount, connection };
    if (!canDecide(input)) return;
    decided.current = true;
    if (firstRunTarget(input) === '/wizard') void navigate('/wizard', { replace: true });
  }, [launchedAtRoot, pathname, prefs, product, modelCount, connection, navigate]);
}

/**
 * The pause contract's writer: the shell's `ib://window` event (which the store keeps), the page's
 * own visibility and a minute without focus become `<html data-window="hidden">`.
 */
export function usePauseContract(): void {
  const store = useStore();
  useEffect(() => {
    const controller = new PauseController(document.documentElement);
    let last = store.getState().window;
    const stopStore = store.subscribe(() => {
      const next = store.getState().window;
      if (next === last) return;
      last = next;
      controller.shell(next);
    });
    const onVisibility = (): void => {
      controller.page(document.hidden);
    };
    const onBlur = (): void => {
      controller.focus(false);
    };
    const onFocus = (): void => {
      controller.focus(true);
    };
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('blur', onBlur);
    window.addEventListener('focus', onFocus);
    return () => {
      stopStore();
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('blur', onBlur);
      window.removeEventListener('focus', onFocus);
      controller.dispose();
    };
  }, [store]);
}
