// A section navigation that follows the scroll: `active` is the section the reader is in, `go(id)`
// is what a click on an entry calls. The arithmetic is `scrollSpy.ts`; this file measures the DOM
// and keeps a click and the scroll it starts from arguing.
import { useCallback, useEffect, useRef, useState } from 'react';

import { activeSectionId, pinHolds, type SectionOffset } from './scrollSpy';

/** Room between where a click lands a section (its `scroll-margin-top`) and the trigger line, so that the section it landed is past the line. */
const LINE_SLACK_PX = 8;

/** How long a scroll must be quiet before it counts as having come to rest (where `scrollend` is missing). */
const REST_AFTER_MS = 120;

/** How long a click waits for its scroll to begin before it takes the container for being at rest already. */
const REST_AFTER_CLICK_MS = 250;

/** The keys that scroll a container. */
const SCROLL_KEYS: ReadonlySet<string> = new Set(['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End']);

export interface ScrollSpyOptions {
  /** The id of the scrolling container (default `main`, the screen area of the shell). */
  readonly container?: string;
}

export interface ScrollSpy {
  readonly active: string;
  readonly go: (id: string) => void;
}

/** A click's claim on the current section, from the click until the reader scrolls on by themselves. */
interface Pin {
  readonly id: string;
  /** Where the container came to rest after the click's scroll; null while that scroll is running. */
  rest: number | null;
  /** The click's scroll has been seen to start (a `scrollend` before that belongs to an earlier scroll). */
  scrolled: boolean;
}

function pixels(value: string): number {
  const parsed = Number.parseFloat(value);
  return Number.isFinite(parsed) ? parsed : 0;
}

/**
 * The trigger line, in px below the top of the container's visible area: below the container's
 * padding and scroll padding (where a sticky header is declared, the CSS way: `scroll-padding-top`),
 * and below where a click lands a section (`scroll-margin-top`).
 */
function triggerLine(container: HTMLElement, sections: readonly HTMLElement[]): number {
  const style = getComputedStyle(container);
  const landing = Math.max(0, ...sections.map((section) => pixels(getComputedStyle(section).scrollMarginTop)));
  return pixels(style.paddingTop) + pixels(style.scrollPaddingTop) + landing + LINE_SLACK_PX;
}

/** The section the reader is in right now, from what the DOM says; null when none of `ids` is on the page. */
function measure(container: HTMLElement, ids: readonly string[]): string | null {
  const elements = ids.flatMap((id) => {
    const element = document.getElementById(id);
    return element === null ? [] : [element];
  });
  // The container's scrolling origin is its padding box, which starts inside its border.
  const origin = container.getBoundingClientRect().top + container.clientTop - container.scrollTop;
  const offsets: SectionOffset[] = elements.map((element) => ({ id: element.id, top: element.getBoundingClientRect().top - origin }));
  return activeSectionId(offsets, {
    scrollTop: container.scrollTop,
    clientHeight: container.clientHeight,
    scrollHeight: container.scrollHeight,
    line: triggerLine(container, elements),
  });
}

/**
 * Which of the sections `ids` (in page order) the reader is in. A click on an entry names its
 * section at once, scrolls there, and keeps naming it, through the whole smooth scroll and after
 * it, until the reader scrolls on (wheel, keys, touch, scrollbar). Then the scroll decides again.
 * The sections are measured again after a scroll, a resize of the container, and a change of the
 * height of the content or of any section (a collapsible, a language, a mode with more sections).
 */
export function useScrollSpy(ids: readonly string[], options: ScrollSpyOptions = {}): ScrollSpy {
  const { container: containerId = 'main' } = options;
  const [active, setActive] = useState(ids[0] ?? '');
  const pin = useRef<Pin | null>(null);
  const timer = useRef(0);
  const key = ids.join('|');

  const settle = useCallback((): void => {
    const held = pin.current;
    const container = document.getElementById(containerId);
    if (held !== null && held.rest === null && container !== null) held.rest = container.scrollTop;
  }, [containerId]);
  const settleIn = useCallback(
    (ms: number): void => {
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(settle, ms);
    },
    [settle],
  );
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );

  useEffect(() => {
    const container = document.getElementById(containerId);
    if (container === null) return undefined;
    const sections = key === '' ? [] : key.split('|');
    // A section that goes away (the Expert ones) cannot stay the one a click named.
    if (pin.current !== null && !sections.includes(pin.current.id)) pin.current = null;

    let frame = 0;
    const update = (): void => {
      frame = 0;
      const held = pin.current;
      if (held !== null) {
        if (pinHolds(held.rest, container.scrollTop)) {
          setActive(held.id);
          return;
        }
        pin.current = null;
      }
      const next = measure(container, sections);
      if (next !== null) setActive(next);
    };
    const schedule = (): void => {
      if (frame === 0) frame = window.requestAnimationFrame(update);
    };
    const onScroll = (): void => {
      const held = pin.current;
      if (held?.rest === null) {
        held.scrolled = true;
        settleIn(REST_AFTER_MS);
      }
      schedule();
    };
    const onScrollEnd = (): void => {
      if (pin.current?.scrolled === true) settle();
    };
    // The reader takes the scroll over from a click's smooth scroll: the browser stops it, so does the pin.
    const takeOver = (): void => {
      // Only a click's scroll that is still running can be taken over: no pin, or one at rest, stays.
      if (pin.current?.rest !== null) return;
      pin.current = null;
      window.clearTimeout(timer.current);
      schedule();
    };
    const onKey = (event: KeyboardEvent): void => {
      if (SCROLL_KEYS.has(event.key)) takeOver();
    };
    // A press on the container itself (not on something in it) is a press on its scrollbar.
    const onPointer = (event: PointerEvent): void => {
      if (event.target === container) takeOver();
    };

    container.addEventListener('scroll', onScroll, { passive: true });
    container.addEventListener('scrollend', onScrollEnd);
    container.addEventListener('wheel', takeOver, { passive: true });
    container.addEventListener('touchmove', takeOver, { passive: true });
    container.addEventListener('pointerdown', onPointer, { passive: true });
    container.addEventListener('keydown', onKey);
    const observer = new ResizeObserver(schedule);
    observer.observe(container);
    if (container.firstElementChild !== null) observer.observe(container.firstElementChild);
    for (const id of sections) {
      const section = document.getElementById(id);
      if (section !== null) observer.observe(section);
    }
    if (pin.current?.rest === null) settleIn(REST_AFTER_CLICK_MS);
    schedule();
    return () => {
      window.cancelAnimationFrame(frame);
      observer.disconnect();
      container.removeEventListener('scroll', onScroll);
      container.removeEventListener('scrollend', onScrollEnd);
      container.removeEventListener('wheel', takeOver);
      container.removeEventListener('touchmove', takeOver);
      container.removeEventListener('pointerdown', onPointer);
      container.removeEventListener('keydown', onKey);
    };
  }, [key, containerId, settle, settleIn]);

  const go = useCallback(
    (id: string): void => {
      const target = document.getElementById(id);
      if (target === null) return;
      pin.current = { id, rest: null, scrolled: false };
      setActive(id);
      settleIn(REST_AFTER_CLICK_MS);
      const still = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      target.scrollIntoView({ block: 'start', behavior: still ? 'auto' : 'smooth' });
    },
    [settleIn],
  );

  return { active, go };
}
