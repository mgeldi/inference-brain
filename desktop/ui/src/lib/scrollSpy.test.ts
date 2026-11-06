import { describe, expect, it } from 'vitest';

import { activeSectionId, BOTTOM_SLACK_PX, pinHolds, REST_TOLERANCE_PX, triggerAt, type ScrollGeometry, type SectionOffset } from './scrollSpy';

// A page of seven sections in a window 800 px high: it scrolls 1700 px (scrollHeight 2500). The
// names are synthetic; the tops are what a settings page looks like.
const SECTIONS: readonly SectionOffset[] = [
  { id: 'a', top: 80 },
  { id: 'b', top: 460 },
  { id: 'c', top: 850 },
  { id: 'd', top: 1400 },
  { id: 'e', top: 1680 },
  { id: 'f', top: 1810 },
  { id: 'g', top: 2090 },
];
const CLIENT = 800;
const HEIGHT = 2500;
const MAX = HEIGHT - CLIENT;
const LINE = 32;
/** Where the line starts to slide: the last screenful of the scroll. */
const SLIDE_FROM = MAX - CLIENT;

function at(scrollTop: number, overrides: Partial<ScrollGeometry> = {}): ScrollGeometry {
  return { scrollTop, clientHeight: CLIENT, scrollHeight: HEIGHT, line: LINE, ...overrides };
}

const pick = (scrollTop: number, overrides: Partial<ScrollGeometry> = {}): string | null => activeSectionId(SECTIONS, at(scrollTop, overrides));

/** The plain rule, with the line fixed: the last section whose top is above it. */
function plain(scrollTop: number): string {
  let found = SECTIONS[0]?.id ?? '';
  for (const section of SECTIONS) if (section.top <= scrollTop + LINE) found = section.id;
  return found;
}

/** The ids in the order a scroll from `from` to `to` in steps of one px names them, each once per run. */
function visited(from: number, to: number): string[] {
  const seen: string[] = [];
  const step = from <= to ? 1 : -1;
  for (let scrollTop = from; step > 0 ? scrollTop <= to : scrollTop >= to; scrollTop += step) {
    const id = pick(scrollTop);
    if (id !== null && seen[seen.length - 1] !== id) seen.push(id);
  }
  return seen;
}

describe('triggerAt', () => {
  it('is the line itself until the last screenful of the scroll begins', () => {
    expect(triggerAt(0, CLIENT, HEIGHT, LINE)).toBe(LINE);
    expect(triggerAt(SLIDE_FROM, CLIENT, HEIGHT, LINE)).toBe(LINE);
  });

  it('slides down in step with the scroll over the last screenful', () => {
    expect(triggerAt(SLIDE_FROM + CLIENT / 2, CLIENT, HEIGHT, LINE)).toBe(LINE + (CLIENT - LINE) / 2);
    expect(triggerAt(SLIDE_FROM + CLIENT / 4, CLIENT, HEIGHT, LINE)).toBe(LINE + (CLIENT - LINE) / 4);
  });

  it('is the bottom edge of the visible area when the scroll is at its end', () => {
    expect(triggerAt(MAX, CLIENT, HEIGHT, LINE)).toBe(CLIENT);
  });

  it('never moves up while the scroll goes down', () => {
    let previous = 0;
    for (let scrollTop = 0; scrollTop <= MAX; scrollTop += 1) {
      const line = triggerAt(scrollTop, CLIENT, HEIGHT, LINE);
      expect(line).toBeGreaterThanOrEqual(previous);
      previous = line;
    }
  });

  it('keeps the line where it is on a page that does not scroll', () => {
    expect(triggerAt(0, 800, 800, LINE)).toBe(LINE);
    expect(triggerAt(0, 800, 803, LINE)).toBe(LINE);
    expect(triggerAt(3, 800, 803, LINE)).toBe(LINE);
  });

  it('slides over what a page has when it scrolls less than a screenful, and starts at the line', () => {
    expect(triggerAt(0, 800, 860, LINE)).toBe(LINE);
    expect(triggerAt(30, 800, 860, LINE)).toBe(LINE + (800 - LINE) / 2);
    expect(triggerAt(60, 800, 860, LINE)).toBe(800);
  });
});

describe('activeSectionId', () => {
  it('says nothing when there are no sections', () => {
    expect(activeSectionId([], at(0))).toBeNull();
  });

  it('starts at the first section, also while its top is still below the line', () => {
    expect(pick(0)).toBe('a');
    expect(activeSectionId([{ id: 'only', top: 300 }], at(0))).toBe('only');
  });

  it('is the last section whose top has crossed the line', () => {
    // A section is current from the scroll where its top is exactly on the line.
    expect(pick(460 - LINE - 1)).toBe('a');
    expect(pick(460 - LINE)).toBe('b');
    expect(pick(850 - LINE - 1)).toBe('b');
    expect(pick(850 - LINE)).toBe('c');
  });

  it('keeps the plain rule until the last screenful of the scroll begins', () => {
    for (let scrollTop = 0; scrollTop <= SLIDE_FROM; scrollTop += 1) expect(pick(scrollTop), `at ${String(scrollTop)}`).toBe(plain(scrollTop));
  });

  it('moves the line down with the container padding and the sticky header: a taller line is crossed later', () => {
    expect(pick(460 - LINE, { line: LINE + 60 })).toBe('b');
    expect(pick(460 - LINE - 59, { line: LINE + 60 })).toBe('b');
    expect(pick(460 - LINE - 61, { line: LINE + 60 })).toBe('a');
  });

  it('names the sections whose tops sit too low for the plain line in turn, over the last screenful', () => {
    // Tops 1400 .. 2090 against a page that scrolls to 1700: the plain line would get to 1732 at most.
    expect(pick(SLIDE_FROM)).toBe('c');
    expect(pick(1200)).toBe('d');
    expect(pick(1300)).toBe('e');
    expect(pick(1400)).toBe('f');
    expect(pick(1500)).toBe('g');
  });

  it('is the last section at the bottom', () => {
    expect(SECTIONS[6]?.top).toBeGreaterThan(MAX + LINE);
    expect(pick(MAX)).toBe('g');
  });

  it('is the last section within a few px of the bottom, a fractional scrollTop included', () => {
    expect(pick(MAX - BOTTOM_SLACK_PX)).toBe('g');
    expect(pick(MAX - 0.4)).toBe('g');
    expect(pick(MAX - 3.5)).toBe('g');
  });

  it('visits every section in order on the way down, and stays on the last one at the end', () => {
    expect(visited(0, MAX)).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g']);
    expect(visited(1500, MAX)).toEqual(['g']);
  });

  it('visits them in the opposite order on the way up', () => {
    expect(visited(MAX, 0)).toEqual(['g', 'f', 'e', 'd', 'c', 'b', 'a']);
  });

  it('never goes back to an earlier section while the scroll goes down', () => {
    const order = SECTIONS.map((section) => section.id);
    let previous = 0;
    for (let scrollTop = 0; scrollTop <= MAX; scrollTop += 1) {
      const index = order.indexOf(pick(scrollTop) ?? '');
      expect(index).toBeGreaterThanOrEqual(previous);
      previous = index;
    }
  });

  it('does not move the line on a page that does not scroll, and it is the first section there', () => {
    const short: readonly SectionOffset[] = [
      { id: 'a', top: 80 },
      { id: 'b', top: 300 },
      { id: 'c', top: 520 },
    ];
    expect(activeSectionId(short, { scrollTop: 0, clientHeight: 800, scrollHeight: 800, line: LINE })).toBe('a');
    // A page that overflows by less than the slack is the same page.
    expect(activeSectionId(short, { scrollTop: 0, clientHeight: 800, scrollHeight: 803, line: LINE })).toBe('a');
    expect(activeSectionId(short, { scrollTop: 3, clientHeight: 800, scrollHeight: 803, line: LINE })).toBe('a');
  });

  it('keeps a page that scrolls only a little from naming a late section at its top', () => {
    const short: readonly SectionOffset[] = [
      { id: 'a', top: 80 },
      { id: 'b', top: 300 },
      { id: 'c', top: 520 },
    ];
    const geometry = { clientHeight: 800, scrollHeight: 860, line: LINE };
    expect(activeSectionId(short, { ...geometry, scrollTop: 0 })).toBe('a');
    expect(activeSectionId(short, { ...geometry, scrollTop: 30 })).toBe('b');
    expect(activeSectionId(short, { ...geometry, scrollTop: 60 })).toBe('c');
  });

  it('is right again when the window gets taller or shorter', () => {
    // Taller: 1300 px of scroll; the line slides over all of it, and the end is the last section.
    expect(pick(100, { clientHeight: 1200 })).toBe('a');
    expect(pick(500, { clientHeight: 1200 })).toBe('c');
    expect(pick(900, { clientHeight: 1200 })).toBe('e');
    expect(pick(1300, { clientHeight: 1200 })).toBe('g');
    // Shorter: 600 px high, 1900 px of scroll; the plain rule holds up to 1300.
    expect(pick(900, { clientHeight: 600 })).toBe('c');
    expect(pick(1300, { clientHeight: 600 })).toBe('c');
    expect(pick(1900, { clientHeight: 600 })).toBe('g');
  });

  it('is right again when a section grows or shrinks (the tops after it move)', () => {
    const grown = SECTIONS.map((section, index) => (index >= 3 ? { ...section, top: section.top + 300 } : section));
    const geometry = at(1400 - LINE);
    expect(activeSectionId(SECTIONS, geometry)).toBe('f');
    expect(activeSectionId(grown, { ...geometry, scrollHeight: HEIGHT + 300 })).toBe('c');
  });

  it('is right at the bottom after the content got shorter and the browser clamped the scroll', () => {
    expect(activeSectionId(SECTIONS, { scrollTop: 1500, clientHeight: CLIENT, scrollHeight: 2300, line: LINE })).toBe('g');
  });
});

describe('pinHolds', () => {
  it('holds while the scroll a click began is still running', () => {
    expect(pinHolds(null, 0)).toBe(true);
    expect(pinHolds(null, 1700)).toBe(true);
  });

  it('holds while the container stays where the scroll came to rest', () => {
    expect(pinHolds(1500, 1500)).toBe(true);
    expect(pinHolds(1500, 1500 + REST_TOLERANCE_PX)).toBe(true);
    expect(pinHolds(1500, 1500 - REST_TOLERANCE_PX)).toBe(true);
  });

  it('lets go when the reader scrolls on', () => {
    expect(pinHolds(1500, 1500 + REST_TOLERANCE_PX + 1)).toBe(false);
    expect(pinHolds(1500, 1200)).toBe(false);
  });
});
