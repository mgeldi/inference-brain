import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { BLUR_PAUSE_MS, PauseController, visibleInterval, type PauseSource, type Tick } from './pause';

/** An element that only records `data-window`. */
function target() {
  const attributes = new Map<string, string>();
  return {
    attributes,
    setAttribute: (name: string, value: string) => {
      attributes.set(name, value);
    },
    removeAttribute: (name: string) => {
      attributes.delete(name);
    },
  };
}

function source(): PauseSource & { set(hidden: boolean): void } {
  let hidden = false;
  const listeners = new Set<() => void>();
  return {
    hidden: () => hidden,
    subscribe(notify) {
      listeners.add(notify);
      return () => {
        listeners.delete(notify);
      };
    },
    set(next) {
      hidden = next;
      for (const listener of listeners) listener();
    },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe('the pause contract writes data-window', () => {
  it('hides the window when the shell says it is not on screen, and shows it again', () => {
    const html = target();
    const pause = new PauseController(html);

    pause.shell({ visible: false, focused: false });
    expect(html.attributes.get('data-window')).toBe('hidden');

    pause.shell({ visible: true, focused: true });
    expect(html.attributes.has('data-window')).toBe(false);
  });

  it('follows the page: document.hidden pauses, coming back resumes', () => {
    const html = target();
    const pause = new PauseController(html);

    pause.page(true);
    expect(html.attributes.get('data-window')).toBe('hidden');
    pause.page(false);
    expect(html.attributes.has('data-window')).toBe(false);
  });

  it('counts a window without focus as hidden only after a minute, and resumes the moment focus returns', () => {
    const html = target();
    const pause = new PauseController(html);

    pause.focus(false);
    vi.advanceTimersByTime(BLUR_PAUSE_MS - 1);
    expect(html.attributes.has('data-window')).toBe(false);
    vi.advanceTimersByTime(1);
    expect(html.attributes.get('data-window')).toBe('hidden');

    pause.focus(true);
    expect(html.attributes.has('data-window')).toBe(false);
  });

  it('forgets a blur that ended before the minute was up', () => {
    const html = target();
    const pause = new PauseController(html);

    pause.focus(false);
    vi.advanceTimersByTime(BLUR_PAUSE_MS / 2);
    pause.focus(true);
    vi.advanceTimersByTime(BLUR_PAUSE_MS * 2);

    expect(html.attributes.has('data-window')).toBe(false);
  });

  it('stays hidden while any one reason holds', () => {
    const html = target();
    const pause = new PauseController(html);

    pause.shell({ visible: false, focused: true });
    pause.page(true);
    pause.page(false);
    expect(pause.hidden).toBe(true);
    pause.shell({ visible: true, focused: true });
    expect(pause.hidden).toBe(false);
  });

  it('writes the attribute only when the answer changes', () => {
    const html = target();
    const set = vi.spyOn(html, 'setAttribute');
    const pause = new PauseController(html);

    pause.page(true);
    pause.page(true);
    pause.shell({ visible: false, focused: true });

    expect(set).toHaveBeenCalledTimes(1);
  });
});

describe('pause_contract_stops_timers_when_the_window_is_hidden_and_catches_up_without_animating_the_gap', () => {
  it('ticks while the window is shown, stops while it is hidden, and says once how long it was away', () => {
    const pause = source();
    const ticks: Tick[] = [];
    const stop = visibleInterval((tick) => ticks.push(tick), 1000, pause);

    vi.advanceTimersByTime(3000);
    expect(ticks).toHaveLength(3);

    pause.set(true);
    vi.advanceTimersByTime(60_000);
    expect(ticks).toHaveLength(3);

    pause.set(false);
    expect(ticks).toHaveLength(4);
    expect(ticks[3]).toEqual({ resumed: true, pausedMs: 60_000 });

    vi.advanceTimersByTime(2000);
    expect(ticks.slice(4)).toEqual([
      { resumed: false, pausedMs: 0 },
      { resumed: false, pausedMs: 0 },
    ]);
    stop();
  });

  it('does not replay the ticks it missed', () => {
    const pause = source();
    const work = vi.fn();
    visibleInterval(work, 1000, pause);

    pause.set(true);
    vi.advanceTimersByTime(10 * 60_000);
    pause.set(false);

    expect(work).toHaveBeenCalledTimes(1);
  });

  it('starts paused when the window is already hidden, and ends when told to', () => {
    const pause = source();
    pause.set(true);
    const work = vi.fn();
    const stop = visibleInterval(work, 1000, pause);

    vi.advanceTimersByTime(5000);
    expect(work).not.toHaveBeenCalled();

    pause.set(false);
    expect(work).toHaveBeenCalledWith(expect.objectContaining({ resumed: true }));
    stop();
    work.mockClear();
    vi.advanceTimersByTime(5000);
    pause.set(true);
    pause.set(false);
    expect(work).not.toHaveBeenCalled();
  });
});
