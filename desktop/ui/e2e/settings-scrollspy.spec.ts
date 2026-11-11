import { expect, test, type Page } from '@playwright/test';

import { ready, settled, shotPath } from './helpers.ts';

// Settings: the section navigation at the left names the section the reader is in. The page is long
// and scrolls inside `#main`; the entry that is current has `aria-current="location"`. The sections
// are read from the page (`section[id]`, in page order, one nav entry each), so a section whose copy
// changes does not break these. Screenshots go to target/desktop-shots/settings-scrollspy/.

/** Where a nav click lands a section below the top of the scroll area (`scroll-mt-6`). */
const LANDING = 24;
/** The trigger line: below the landing, so that a section a click landed has crossed it. */
const LINE = LANDING + 8;
/** A section whose top sits this far below the top has not crossed the line. */
const BELOW = 200;

type Lang = 'en' | 'de';

async function open(page: Page, lang: Lang, mode: 'simple' | 'expert' = 'simple'): Promise<void> {
  await page.goto(`/?scenario=ready&lang=${lang}&mode=${mode}#/settings`);
  await ready(page);
  await expect(page.locator('#diagnostics')).toBeVisible();
  await settled(page);
}

/** The ids of the sections on the page, in page order (also the order of the nav entries). */
function sectionIds(page: Page): Promise<string[]> {
  return page.evaluate(() => [...document.querySelectorAll('#main section[id]')].map((section) => section.id));
}

/** The id of the section whose nav entry is current, or null when no entry is, or more than one is. */
function current(page: Page): Promise<string | null> {
  return page.evaluate(() => {
    const ids = [...document.querySelectorAll('#main section[id]')].map((section) => section.id);
    const entries = [...document.querySelectorAll('#main nav button')];
    const marked = entries.flatMap((entry, index) => (entry.getAttribute('aria-current') === 'location' ? [index] : []));
    const only = marked.length === 1 ? marked[0] : undefined;
    return only === undefined ? null : (ids[only] ?? null);
  });
}

/** How far the area can scroll, and where it is. */
function scrollState(page: Page): Promise<{ top: number; max: number }> {
  return page.evaluate(() => {
    const main = document.getElementById('main');
    if (main === null) throw new Error('no scroll area');
    return { top: main.scrollTop, max: main.scrollHeight - main.clientHeight };
  });
}

/** Where the last screenful of the scroll begins: above it the line is where it is. */
async function slideFrom(page: Page): Promise<number> {
  return page.evaluate(() => {
    const main = document.getElementById('main');
    if (main === null) throw new Error('no scroll area');
    return main.scrollHeight - 2 * main.clientHeight;
  });
}

function scrollTo(page: Page, top: number): Promise<void> {
  return page.evaluate((to) => {
    const main = document.getElementById('main');
    if (main === null) throw new Error('no scroll area');
    main.scrollTop = to;
  }, top);
}

/** Scrolls so that the section's top is `offset` px below the top of the scroll area; returns the scroll it took. */
function scrollSectionTo(page: Page, id: string, offset: number): Promise<number> {
  return page.evaluate(
    ({ id: target, offset: gap }) => {
      const main = document.getElementById('main');
      const section = document.getElementById(target);
      if (main === null || section === null) throw new Error(`no ${target}`);
      main.scrollTop += section.getBoundingClientRect().top - main.getBoundingClientRect().top - gap;
      return main.scrollTop;
    },
    { id, offset },
  );
}

/** How far the section's top is below the top of the scroll area. */
function topOf(page: Page, id: string): Promise<number> {
  return page.evaluate((target) => {
    const main = document.getElementById('main');
    const section = document.getElementById(target);
    if (main === null || section === null) throw new Error(`no ${target}`);
    return section.getBoundingClientRect().top - main.getBoundingClientRect().top;
  }, id);
}

/**
 * The section a person would name from the page as it is: the last one when the area is scrolled to
 * its end, else the last one whose top is above the trigger line, else the first. The line is `LINE`
 * px down, and slides down to the bottom edge over the last screenful of the scroll.
 */
function expected(page: Page): Promise<string> {
  return page.evaluate((line) => {
    const main = document.getElementById('main');
    if (main === null) throw new Error('no scroll area');
    const sections = [...main.querySelectorAll('section[id]')];
    const last = sections[sections.length - 1];
    const first = sections[0];
    if (last === undefined || first === undefined) throw new Error('no sections');
    const max = main.scrollHeight - main.clientHeight;
    if (max > 4 && main.scrollTop >= max - 4) return last.id;
    const range = Math.min(main.clientHeight, max);
    const progress = max > 4 ? Math.min(Math.max((main.scrollTop - (max - range)) / range, 0), 1) : 0;
    const trigger = line + (main.clientHeight - line) * progress;
    const top = main.getBoundingClientRect().top;
    let found = first;
    for (const section of sections) if (section.getBoundingClientRect().top - top <= trigger) found = section;
    return found.id;
  }, LINE);
}

/** Starts writing down which section is current each time the nav changes; read it with `history`. */
function recordHistory(page: Page): Promise<void> {
  return page.evaluate(() => {
    const nav = document.querySelector('#main nav');
    if (nav === null) throw new Error('no nav');
    const seen: string[] = [];
    const read = (): void => {
      const ids = [...document.querySelectorAll('#main section[id]')].map((section) => section.id);
      const entries = [...nav.querySelectorAll('button')];
      const index = entries.findIndex((entry) => entry.getAttribute('aria-current') === 'location');
      const id = ids[index] ?? 'none';
      if (seen[seen.length - 1] !== id) seen.push(id);
    };
    read();
    new MutationObserver(read).observe(nav, { attributes: true, attributeFilter: ['aria-current'], subtree: true });
    Reflect.set(window, 'spyHistory', seen);
  });
}

function history(page: Page): Promise<string[]> {
  return page.evaluate(() => [...((Reflect.get(window, 'spyHistory') as string[] | undefined) ?? [])]);
}

/** Waits until the scroll area has stood still for a quarter of a second, and returns where it is. */
function atRest(page: Page): Promise<number> {
  return page.evaluate(
    () =>
      new Promise<number>((resolve) => {
        const main = document.getElementById('main');
        if (main === null) throw new Error('no scroll area');
        let last = main.scrollTop;
        let still = 0;
        const timer = window.setInterval(() => {
          still = Math.abs(main.scrollTop - last) < 0.5 ? still + 1 : 0;
          last = main.scrollTop;
          if (still >= 4) {
            window.clearInterval(timer);
            resolve(last);
          }
        }, 60);
      }),
  );
}

const nav = (page: Page, name: string) => page.locator('#main nav').getByRole('button', { name, exact: true });

for (const lang of ['en', 'de'] as const) {
  const label = (en: string, de: string): string => (lang === 'en' ? en : de);

  test.describe(`the section nav follows the scroll (${lang})`, () => {
    test('names the last section at the bottom of the page, although its top never gets up to the line', async ({ page }) => {
      await open(page, lang);
      const ids = await sectionIds(page);
      expect(ids).toEqual(['general', 'appearance', 'connection', 'cache', 'lease', 'energy', 'credentials', 'api', 'diagnostics']);
      await expect.poll(() => current(page)).toBe('general');

      const { max } = await scrollState(page);
      expect(max, 'the fixture page has to scroll for this to mean anything').toBeGreaterThan(400);
      await scrollTo(page, max);
      // The cause of the bug: with the page at its end, the last section is still far below the line.
      expect(await topOf(page, 'diagnostics')).toBeGreaterThan(LINE + 100);
      await expect.poll(() => current(page)).toBe('diagnostics');

      // Within a few px of the end counts as the end.
      await scrollTo(page, max - 3);
      await expect.poll(() => current(page)).toBe('diagnostics');
      await scrollTo(page, max - 60);
      await expect.poll(() => current(page)).toBe(await expected(page));

      await scrollTo(page, max);
      await expect.poll(() => current(page)).toBe('diagnostics');
      await settled(page);
      await page.screenshot({ path: shotPath('settings-scrollspy', 'bottom', lang) });
    });

    test('names the section whose top has crossed the line, with no lag, in the middle of the page', async ({ page }) => {
      await open(page, lang);
      const ids = await sectionIds(page);
      let checked = 0;
      for (const [index, id] of ids.entries()) {
        const plainUntil = await slideFrom(page);
        // Landed where a click puts it: this section, where the line has not started to slide yet.
        await scrollTo(page, 0);
        const landed = await scrollSectionTo(page, id, LANDING);
        if (landed < plainUntil) {
          await expect.poll(() => current(page), `${id} landed at the top`).toBe(id);
          checked += 1;
        }
        // 200 px below the top: not yet, an earlier one (the last that has crossed the line).
        await scrollTo(page, 0);
        const approaching = await scrollSectionTo(page, id, BELOW);
        if (index > 0 && approaching < plainUntil) {
          await expect.poll(() => current(page), `${id} still ${String(BELOW)} px down`).toBe(await expected(page));
          expect(await current(page)).not.toBe(id);
          checked += 1;
        }
      }
      expect(checked, 'the sections above the last screenful can all be reached by the plain line').toBeGreaterThanOrEqual(4);

      // All the way down in steps: at each the nav names what a person reads off the page.
      const { max } = await scrollState(page);
      for (let top = 0; top < max - 8; top += 130) {
        await scrollTo(page, top);
        await expect.poll(() => current(page), `scrolled to ${String(top)} of ${String(max)}`).toBe(await expected(page));
      }
      // Just short of the end, with Lending and Energy above the fold: not an old section.
      await scrollTo(page, max - 12);
      await expect.poll(() => current(page)).toBe(await expected(page));
      expect(await current(page)).not.toBe('cache');

      // Half way down, for the screenshot.
      await scrollTo(page, Math.round(max / 2));
      await expect.poll(() => current(page)).toBe(await expected(page));
      await settled(page);
      await page.screenshot({ path: shotPath('settings-scrollspy', 'middle', lang) });
    });

    test('visits every section in order on the way down, through the last screenful, and back up', async ({ page }) => {
      await open(page, lang);
      const ids = await sectionIds(page);
      const { max } = await scrollState(page);
      const tops = [...Array.from({ length: Math.floor(max / 25) + 1 }, (_, step) => step * 25), max];

      const down: string[] = [];
      const where = new Map<string, number[]>();
      for (const top of tops) {
        await scrollTo(page, top);
        await expect.poll(() => current(page), `down at ${String(top)} of ${String(max)}`).toBe(await expected(page));
        const id = await current(page);
        if (id === null) throw new Error(`nothing is current at ${String(top)}`);
        if (down[down.length - 1] !== id) down.push(id);
        where.set(id, [...(where.get(id) ?? []), top]);
      }
      // Energy, Credentials, Diagnostics: each one in its turn, and fully scrolled stays on the last.
      expect(down).toEqual(ids);
      expect(down.slice(-3)).toEqual(['credentials', 'api', 'diagnostics']);
      expect(await current(page)).toBe('diagnostics');

      const up: string[] = [];
      for (const top of [...tops].reverse()) {
        await scrollTo(page, top);
        await expect.poll(() => current(page), `up at ${String(top)} of ${String(max)}`).toBe(await expected(page));
        const id = await current(page);
        if (id !== null && up[up.length - 1] !== id) up.push(id);
      }
      expect(up).toEqual([...ids].reverse());

      // Credentials, named by the scroll alone, for the screenshot.
      const credentials = where.get('credentials') ?? [];
      const middle = credentials[Math.floor(credentials.length / 2)];
      if (middle === undefined) throw new Error('credentials was never current');
      await scrollTo(page, middle);
      await expect.poll(() => current(page)).toBe('credentials');
      await settled(page);
      await page.screenshot({ path: shotPath('settings-scrollspy', 'credentials', lang) });
    });

    test('a click on an entry names its section at once and keeps it through the scroll', async ({ page }) => {
      await open(page, lang);
      await recordHistory(page);
      await nav(page, label('Credentials', 'Zugangsdaten')).click();
      // At once: before the smooth scroll has got anywhere.
      await expect.poll(() => current(page)).toBe('credentials');
      await atRest(page);
      await page.waitForTimeout(400);
      expect(await current(page)).toBe('credentials');
      // The scroll passed Sleep, Lending and Energy on the way; none of them was ever named.
      expect(await history(page)).toEqual(['general', 'credentials']);
      // The page cannot scroll Credentials up to the top, and it is not the last section: the click still wins.
      expect((await scrollState(page)).top).toBeGreaterThan(0);

      // The reader scrolls on by themselves: the scroll decides again.
      await scrollTo(page, 300);
      await expect.poll(() => current(page)).toBe(await expected(page));
      expect(await current(page)).not.toBe('credentials');
    });

    test('a click on an entry above the current one scrolls up through the sections without naming them', async ({ page }) => {
      await open(page, lang);
      const { max } = await scrollState(page);
      await scrollTo(page, max);
      await expect.poll(() => current(page)).toBe('diagnostics');
      await recordHistory(page);
      await nav(page, label('Connection', 'Verbindung')).click();
      await expect.poll(() => current(page)).toBe('connection');
      await atRest(page);
      await page.waitForTimeout(400);
      expect(await current(page)).toBe('connection');
      expect(await history(page)).toEqual(['diagnostics', 'connection']);
    });
  });
}

test.describe('the section nav stays right when the page changes', () => {
  test('after the window is resized, at the bottom and in the middle', async ({ page }) => {
    await open(page, 'en');
    const { max } = await scrollState(page);
    await scrollTo(page, max);
    await expect.poll(() => current(page)).toBe('diagnostics');

    // Shorter and taller: the page is at its end in both, scrolled or clamped by the browser.
    await page.setViewportSize({ width: 1440, height: 640 });
    await expect.poll(() => current(page)).toBe('diagnostics');
    await page.setViewportSize({ width: 1440, height: 1100 });
    await expect.poll(async () => ((await scrollState(page)).max > 0 ? current(page) : 'general')).toBe(await expected(page));

    // In the middle: the resize moves the sections, the nav follows to what the page shows.
    await scrollSectionTo(page, 'connection', LANDING);
    await expect.poll(() => current(page)).toBe('connection');
    await page.setViewportSize({ width: 1440, height: 760 });
    await expect.poll(() => current(page)).toBe(await expected(page));
    await page.setViewportSize({ width: 1100, height: 760 });
    await expect.poll(() => current(page)).toBe(await expected(page));
    await scrollSectionTo(page, 'cache', LANDING);
    await expect.poll(() => current(page)).toBe(await expected(page));
    // A narrow window puts the nav above the sections; the tracking is the same.
    await page.setViewportSize({ width: 800, height: 520 });
    await scrollSectionTo(page, 'lease', LANDING);
    await expect.poll(() => current(page)).toBe(await expected(page));
    const narrow = await scrollState(page);
    await scrollTo(page, narrow.max);
    await expect.poll(() => current(page)).toBe('diagnostics');
  });

  test('after the Simple and Expert tabs are switched', async ({ page }) => {
    await open(page, 'en');
    const { max } = await scrollState(page);
    await scrollTo(page, max);
    await expect.poll(() => current(page)).toBe('diagnostics');

    await page.getByRole('tab', { name: 'Expert' }).click();
    await expect(page.locator('#hooks')).toBeVisible();
    expect(await sectionIds(page)).toEqual(['general', 'appearance', 'connection', 'cache', 'lease', 'energy', 'credentials', 'api', 'diagnostics', 'gateway', 'sidecar', 'hooks']);
    // The page is longer and the area is no longer at its end: the nav names what the page shows there.
    await expect.poll(() => current(page)).toBe(await expected(page));
    const taller = await scrollState(page);
    await scrollTo(page, taller.max);
    await expect.poll(() => current(page)).toBe('hooks');
    await expect(page.locator('#main nav')).toBeInViewport();

    // Back to Simple: the page is shorter, and the nav names what the page shows. From the end of
    // the short page it is the last section again.
    await page.getByRole('tab', { name: 'Simple' }).click();
    await expect(page.locator('#hooks')).toHaveCount(0);
    await expect.poll(() => current(page)).toBe(await expected(page));
    await scrollTo(page, (await scrollState(page)).max);
    await expect.poll(() => current(page)).toBe('diagnostics');

    // A click on an Expert entry names it; leaving Expert while it is named hands over to the scroll.
    await page.getByRole('tab', { name: 'Expert' }).click();
    await nav(page, 'Gateway').click();
    await expect.poll(() => current(page)).toBe('gateway');
    await atRest(page);
    await page.waitForTimeout(300);
    expect(await current(page)).toBe('gateway');
    await page.getByRole('tab', { name: 'Simple' }).click();
    await expect(page.locator('#gateway')).toHaveCount(0);
    await expect.poll(() => current(page)).toBe(await expected(page));
  });

  test('a different page opens at its top and Back restores Settings', async ({ page }) => {
    await open(page, 'en', 'expert');
    await scrollTo(page, (await scrollState(page)).max);
    await expect.poll(() => current(page)).toBe('hooks');
    const saved = (await scrollState(page)).top;
    await page.locator('aside nav a[href="#/"]').click();
    await expect(page).toHaveURL(/#\/$/);
    await expect.poll(async () => (await scrollState(page)).top).toBe(0);
    await page.goBack();
    await expect(page).toHaveURL(/#\/settings$/);
    await expect.poll(async () => (await scrollState(page)).top).toBe(saved);
  });

  test('after a section changes its height: a collapsible opens and closes', async ({ page }) => {
    await open(page, 'en');
    const { max } = await scrollState(page);
    await scrollTo(page, max);
    await expect.poll(() => current(page)).toBe('diagnostics');
    const before = await scrollState(page);

    // Opening it makes the page longer under the reader, who is then no longer at the end.
    await page.locator('#diagnostics summary').click();
    await expect.poll(async () => (await scrollState(page)).max).toBeGreaterThan(before.max);
    await expect.poll(() => current(page)).toBe(await expected(page));
    const longer = await scrollState(page);
    await scrollTo(page, longer.max);
    await expect.poll(() => current(page)).toBe('diagnostics');

    // Closing it takes the page back, and the scroll with it to the end.
    await page.locator('#diagnostics summary').click();
    await expect.poll(async () => (await scrollState(page)).max).toBeLessThanOrEqual(before.max);
    await expect.poll(() => current(page)).toBe('diagnostics');

    // A section above grows while the reader is in the middle: what was current stays right.
    await scrollSectionTo(page, 'connection', LANDING);
    await expect.poll(() => current(page)).toBe('connection');
    await page.evaluate(() => {
      const section = document.getElementById('general');
      if (section === null) throw new Error('no general section');
      const filler = document.createElement('div');
      filler.setAttribute('data-filler', '');
      filler.style.height = '400px';
      section.append(filler);
    });
    await expect.poll(() => current(page)).toBe(await expected(page));
    await page.evaluate(() => {
      document.querySelector('[data-filler]')?.remove();
    });
    await expect.poll(() => current(page)).toBe(await expected(page));
  });

  test('keeps the line below a sticky header that the area declares as scroll padding', async ({ page }) => {
    await open(page, 'en');
    // A header of 80 px that sticks at the top: a section is landed below it, so the line moves down with it.
    await page.evaluate(() => {
      const main = document.getElementById('main');
      if (main === null) throw new Error('no scroll area');
      main.style.scrollPaddingTop = '80px';
    });
    for (const id of ['connection', 'cache']) {
      await page.evaluate((target) => {
        document.getElementById(target)?.scrollIntoView({ block: 'start' });
      }, id);
      expect(await topOf(page, id)).toBeCloseTo(80 + LANDING, 0);
      await expect.poll(() => current(page), `${id} landed below the header`).toBe(id);
    }
  });

  test('a wheel turn after a click takes the scroll back from the click', async ({ page }) => {
    await open(page, 'en');
    await nav(page, 'Credentials').click();
    await expect.poll(() => current(page)).toBe('credentials');
    await atRest(page);
    await page.waitForTimeout(300);
    expect(await current(page)).toBe('credentials');

    const box = await page.locator('#main').boundingBox();
    if (box === null) throw new Error('no scroll area');
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, -500);
    await atRest(page);
    await expect.poll(() => current(page)).toBe(await expected(page));
    expect(await current(page)).not.toBe('credentials');
  });
});
