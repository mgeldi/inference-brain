// The pause contract (design-system.md "Motion"). Hyprland sends no visibility event when a window
// changes workspace, so the app decides for itself whether it is being looked at and writes
// `<html data-window="hidden">`: the shell says the window is hidden to the tray, the page says
// `document.hidden`, or the window has been without focus for a minute. CSS animations pause under
// that attribute (tokens.css); every JavaScript loop reads the same flag through `visibleInterval`
// below and stops. Nothing replays on return: a loop is told once how long it was away.
import { WINDOW_ATTRIBUTE } from '../lib/windowState';

/** How long a window may stay without focus before it counts as hidden. */
export const BLUR_PAUSE_MS = 60_000;

/** The part of an element the contract writes to. */
export interface FlagTarget {
  setAttribute(name: string, value: string): void;
  removeAttribute(name: string): void;
}

/** The timers the controller uses; the global ones by default, fake ones in a test. */
export interface Timers {
  setTimeout(callback: () => void, ms: number): unknown;
  clearTimeout(handle: unknown): void;
}

const GLOBAL_TIMERS: Timers = {
  setTimeout: (callback, ms) => globalThis.setTimeout(callback, ms),
  clearTimeout: (handle) => {
    globalThis.clearTimeout(handle as ReturnType<typeof setTimeout>);
  },
};

/**
 * Folds the three reasons to pause into the one attribute. The window is hidden when the shell
 * says so, when the page says so, or when it has been blurred for `BLUR_PAUSE_MS`.
 */
export class PauseController {
  private shellHidden = false;
  private pageHidden = false;
  private blurred = false;
  private blurTimer: unknown = null;
  private written: boolean | null = null;

  constructor(
    private readonly target: FlagTarget,
    private readonly timers: Timers = GLOBAL_TIMERS,
  ) {}

  /** `ib://window`: whether the shell has the window on screen, and whether it has the focus. */
  shell(state: { readonly visible: boolean; readonly focused: boolean }): void {
    this.shellHidden = !state.visible;
    this.focus(state.focused);
  }

  /** `visibilitychange`: what the page itself knows. */
  page(hidden: boolean): void {
    this.pageHidden = hidden;
    this.write();
  }

  /** Focus left or came back. Coming back resumes at once; leaving starts the minute. */
  focus(focused: boolean): void {
    if (focused) {
      this.clearBlurTimer();
      this.blurred = false;
    } else if (this.blurTimer === null && !this.blurred) {
      this.blurTimer = this.timers.setTimeout(() => {
        this.blurTimer = null;
        this.blurred = true;
        this.write();
      }, BLUR_PAUSE_MS);
    }
    this.write();
  }

  /** Whether the window counts as hidden right now. */
  get hidden(): boolean {
    return this.shellHidden || this.pageHidden || this.blurred;
  }

  /** Stops the minute that is running. */
  dispose(): void {
    this.clearBlurTimer();
  }

  private clearBlurTimer(): void {
    if (this.blurTimer !== null) this.timers.clearTimeout(this.blurTimer);
    this.blurTimer = null;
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
