// The arithmetic of a section navigation that follows the scroll: which section is the reader in?
// Pure on purpose: the DOM measuring and the click handling live in `useScrollSpy.ts`, and this file
// is what the unit tests pin down.

/** A section and where its top is, in px from the top of the container's scrollable content. */
export interface SectionOffset {
  readonly id: string;
  readonly top: number;
}

/** What the container reports about itself (all in px), and where the trigger line sits. */
export interface ScrollGeometry {
  readonly scrollTop: number;
  readonly clientHeight: number;
  readonly scrollHeight: number;
  /** The trigger line: px below the top edge of the container's visible area. */
  readonly line: number;
}

/** How near the end of the scroll counts as "at the bottom": a fractional scrollTop and rounding never leave the last section unreachable. */
export const BOTTOM_SLACK_PX = 4;

/** A scroll that moved less than this since it came to rest is the browser rounding, not the reader. */
export const REST_TOLERANCE_PX = 2;

/**
 * The trigger line's distance below the top of the visible area, at `scrollTop`: `line` for most of
 * the page, then sliding down to the bottom edge (`clientHeight`) over the last screenful of the
 * scroll, in step with the scroll. A page that does not scroll keeps the line where it is, and one
 * that scrolls less than a screenful slides it over what it has.
 */
export function triggerAt(scrollTop: number, clientHeight: number, scrollHeight: number, line: number): number {
  const maxScroll = scrollHeight - clientHeight;
  if (maxScroll <= BOTTOM_SLACK_PX) return line;
  const range = Math.min(clientHeight, maxScroll);
  const progress = Math.min(Math.max((scrollTop - (maxScroll - range)) / range, 0), 1);
  return line + (clientHeight - line) * progress;
}

/**
 * The section the reader is in: the last one whose top has crossed the trigger line, the first one
 * before any has. The line sits `geometry.line` px below the top of the visible area, and slides
 * down to the bottom edge over the last screenful of the scroll (`triggerAt`).
 *
 * That slide is what makes the last sections reachable. A page stops scrolling before their tops
 * can get up to a line near the top; with the line on its way down, each of them is crossed in its
 * turn, and at the very end (within `BOTTOM_SLACK_PX`) the last section is the current one.
 */
export function activeSectionId(sections: readonly SectionOffset[], geometry: ScrollGeometry): string | null {
  const last = sections[sections.length - 1];
  if (last === undefined) return null;
  const { scrollTop, clientHeight, scrollHeight, line } = geometry;
  const maxScroll = scrollHeight - clientHeight;
  if (maxScroll > BOTTOM_SLACK_PX && scrollTop >= maxScroll - BOTTOM_SLACK_PX) return last.id;
  const threshold = scrollTop + triggerAt(scrollTop, clientHeight, scrollHeight, line);
  let found = sections[0];
  for (const section of sections) {
    if (section.top <= threshold) found = section;
  }
  return found?.id ?? null;
}

/**
 * Whether a nav click still decides the current section: the scroll it began has not come to rest
 * yet (`rest` is null), or it has and the container is still where it came to rest.
 */
export function pinHolds(rest: number | null, scrollTop: number): boolean {
  return rest === null || Math.abs(scrollTop - rest) <= REST_TOLERANCE_PX;
}
