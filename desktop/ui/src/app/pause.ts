// The pause contract (design-system.md "Motion"). Hyprland sends no visibility event when a window
// changes workspace, so the app decides for itself whether it is being looked at and writes
// `<html data-window="hidden">`: the shell says the window is hidden to the tray, the page says
// `document.hidden`. A window without focus is not hidden: it stands on a second screen, and a
// person watches its graphs there while they work in another app. CSS animations pause under that
// attribute (tokens.css); every JavaScript loop reads the same flag through `visibleInterval` below
// and stops. Nothing replays on return: a loop is told once how long it was away.
import { WINDOW_ATTRIBUTE } from '../lib/windowState';

/** The part of an element the contract writes to. */
export interface FlagTarget {
  setAttribute(name: string, value: string): void;
  removeAttribute(name: string): void;
}

/** Folds the two reasons to pause into the one attribute: the shell says so, or the page does. */
export class PauseController {
  private shellHidden = false;
  private pageHidden = false;
  private written: boolean | null = null;

  constructor(private readonly target: FlagTarget) {}

  /** `ib://window`: whether the shell has the window on screen. */
  shell(state: { readonly visible: boolean }): void {
    this.shellHidden = !state.visible;
    this.write();
  }

  /** `visibilitychange`: what the page itself knows. */
  page(hidden: boolean): void {
    this.pageHidden = hidden;
    this.write();
  }

  /** Whether the window counts as hidden right now. */
  get hidden(): boolean {
    return this.shellHidden || this.pageHidden;
  }

  private write(): void {
    const hidden = this.hidden;
    if (hidden === this.written) return;
    this.written = hidden;
    if (hidden) this.target.setAttribute(WINDOW_ATTRIBUTE, 'hidden');
    else this.target.removeAttribute(WINDOW_ATTRIBUTE);
  }
}

/** Where a loop learns that the window was hidden or came back. */
export interface PauseSource {
  hidden(): boolean;
  /** Calls `notify` after every change; returns the function that stops it. */
  subscribe(notify: () => void): () => void;
}

/** The source the page has: the attribute the controller writes, watched for changes. */
export function attributePauseSource(root: Element = document.documentElement): PauseSource {
  return {
    hidden: () => root.getAttribute(WINDOW_ATTRIBUTE) === 'hidden',
    subscribe(notify) {
      const observer = new MutationObserver(notify);
      observer.observe(root, { attributes: true, attributeFilter: [WINDOW_ATTRIBUTE] });
      return () => {
        observer.disconnect();
      };
    },
  };
}

/** What a loop is told on each call. */
export interface Tick {
  /** The window was hidden and is back: this one call stands for all the calls that did not happen. */
  readonly resumed: boolean;
  /** How long the loop was paused; 0 on an ordinary tick. */
  readonly pausedMs: number;
}

export interface Clock {
  setInterval(callback: () => void, ms: number): unknown;
  clearInterval(handle: unknown): void;
  now(): number;
}

const GLOBAL_CLOCK: Clock = {
  setInterval: (callback, ms) => globalThis.setInterval(callback, ms),
  clearInterval: (handle) => {
    globalThis.clearInterval(handle as ReturnType<typeof setInterval>);
  },
  now: () => Date.now(),
};

/**
 * `work` every `everyMs` while the window is shown. While it is hidden nothing runs; when it comes
 * back `work` is called once with `resumed: true` (the loop catches up from data, without animating
 * the gap) and the interval starts again. Returns the function that ends the loop.
 */
export function visibleInterval(
  work: (tick: Tick) => void,
  everyMs: number,
  source: PauseSource = attributePauseSource(),
  clock: Clock = GLOBAL_CLOCK,
): () => void {
  let handle: unknown = null;
  let pausedAt: number | null = null;
  const run = (): void => {
    handle = clock.setInterval(() => {
      work({ resumed: false, pausedMs: 0 });
    }, everyMs);
  };
  const stop = (): void => {
    if (handle !== null) clock.clearInterval(handle);
    handle = null;
  };
  const sync = (): void => {
    if (source.hidden()) {
      pausedAt ??= clock.now();
      stop();
      return;
    }
    if (pausedAt === null) return;
    const away = clock.now() - pausedAt;
    pausedAt = null;
    work({ resumed: true, pausedMs: away });
    run();
  };
  if (source.hidden()) pausedAt = clock.now();
  else run();
  const unsubscribe = source.subscribe(sync);
  return () => {
    unsubscribe();
    stop();
  };
}
