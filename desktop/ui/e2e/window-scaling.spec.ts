import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, settled } from './helpers.ts';

// Nothing of Settings or of the model page's Expert view is hidden by the edges of a small window.
// The desktop shell zooms its webview by the factor of the size (Settings > Appearance > Size), so the
// page is laid out in the CSS pixels of the window divided by that factor: a 1366 x 768 screen at 125 %
// display scaling gives a window of 1093 x 614, and Large (125 %) lays the page out in 874 x 491; the
// smallest window the shell allows, 800 x 520, gets 640 x 416. The fixture would zoom its own root
// instead, which is not the same layout, so these specs set that viewport and keep the standard size.
// What they pin: a menu opens inside the window and its whole list can be reached; a jump to a
// section or a link to a field leaves the window panel (top bar included) where it is; a control the
// keyboard comes to is not under the apply bar. English and German, the longer words, both.

const WINDOWS = [
  { name: '1093 x 614 window at Large', width: 874, height: 491 },
  { name: '800 x 520 window at Large', width: 640, height: 416 },
] as const;
const LANGS = ['en', 'de'] as const;

type Lang = (typeof LANGS)[number];
type Viewport = (typeof WINDOWS)[number];

const MODEL = 'aster-35b-a3b';
/** The triggers of a menu, a select or a bubble: what opens something that floats. */
const TRIGGERS = '[role=combobox], [aria-haspopup]:not([aria-haspopup=false])';
/** What an open menu, select or bubble draws: the first child of Radix's positioned wrapper. */
const FLOATING = '[data-radix-popper-content-wrapper] > *';
const SECTIONS = /^(Settings sections|Abschnitte der Einstellungen)$/;
const RAW_LINK = /^(Edit the raw arguments|Rohargumente bearbeiten)$/;

async function open(page: Page, route: string, lang: Lang, viewport: Viewport): Promise<void> {
  await page.setViewportSize({ width: viewport.width, height: viewport.height });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&theme=dark&lang=${lang}&mode=expert#${route}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  if (route.startsWith('/models/')) {
    await expect(page.locator('#md-expert-head')).toBeVisible();
    await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  } else {
    await expect(page.locator('#hooks')).toBeVisible();
  }
  await settled(page);
}

/** The window panel: the rounded area that holds the top bar and the screen. It has nothing to scroll, and its top bar is in the window. */
function panelOf(page: Page): Promise<{ range: number; scrolled: number; barTop: number }> {
  return page.evaluate(() => {
    const panel = document.getElementById('main')?.parentElement;
    if (panel === null || panel === undefined) throw new Error('no window panel');
    return { range: panel.scrollHeight - panel.clientHeight, scrolled: panel.scrollTop, barTop: Math.round(panel.getBoundingClientRect().top + 1) };
  });
}

/** Waits until the screen area has stopped scrolling (the smooth scroll of a click has ended). */
function scrollRested(page: Page): Promise<void> {
  return page.evaluate(async () => {
    const main = document.getElementById('main');
    if (main === null) throw new Error('no scroll area');
    let last = -1;
    while (main.scrollTop !== last) {
      last = main.scrollTop;
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  });
}

async function expectPanelInPlace(page: Page, where: string): Promise<void> {
  const panel = await panelOf(page);
  expect(panel.range, `${where}: nothing sticks out of the window panel, so nothing can shift it`).toBe(0);
  expect(panel.scrolled, `${where}: the window panel is not shifted`).toBe(0);
  expect(panel.barTop, `${where}: the top bar is in the window`).toBeGreaterThanOrEqual(0);
}

/** Whether `box` lies inside the window, and the words for a failure. */
function inside(box: { x: number; y: number; width: number; height: number } | null, viewport: Viewport): { ok: boolean; words: string } {
  if (box === null) return { ok: false, words: 'not drawn' };
  const ok = box.x >= 0 && box.y >= 0 && box.x + box.width <= viewport.width && box.y + box.height <= viewport.height;
  return { ok, words: `${String(Math.round(box.x))},${String(Math.round(box.y))} ${String(Math.round(box.width))} x ${String(Math.round(box.height))} in ${String(viewport.width)} x ${String(viewport.height)}` };
}

/** Opens every menu, select and bubble of the page, and its submenus, and says where each one is, inside the window or not. */
async function openFloating(page: Page, viewport: Viewport): Promise<string[]> {
  const outside: string[] = [];
  const count = await page.locator(TRIGGERS).count();
  const look = async (name: string): Promise<void> => {
    await settled(page);
    const box = await page.locator(FLOATING).last().boundingBox();
    const where = inside(box, viewport);
    if (!where.ok) outside.push(`${name} (${where.words})`);
  };
  for (let index = 0; index < count; index += 1) {
    const trigger = page.locator(TRIGGERS).nth(index);
    if (!(await trigger.isVisible()) || (await trigger.isDisabled())) continue;
    const name = (await trigger.getAttribute('aria-label')) ?? (await trigger.innerText());
    await trigger.click();
    await expect(page.locator(FLOATING).last()).toBeVisible();
    await look(name);
    const submenus = page.getByRole('menuitem').and(page.locator('[aria-haspopup=menu]'));
    for (let sub = 0; sub < (await submenus.count()); sub += 1) {
      await submenus.nth(sub).hover();
      await page.keyboard.press('ArrowRight');
      await look(`${name} > ${(await submenus.nth(sub).innerText()).split('\n')[0] ?? ''}`);
      await page.keyboard.press('ArrowLeft');
    }
    await page.keyboard.press('Escape');
    await expect(page.locator(FLOATING)).toHaveCount(0);
  }
  return outside;
}

const hooks = (page: Page): Locator => page.getByRole('navigation', { name: SECTIONS }).getByRole('button').last();

for (const viewport of WINDOWS) {
  for (const lang of LANGS) {
    const where = `${viewport.name}, ${lang}`;

    test.describe(`Settings, Expert, ${where}`, () => {
      test('a jump to the last section leaves the window panel where it is', async ({ page }) => {
        await open(page, '/settings', lang, viewport);
        await expectPanelInPlace(page, 'before the jump');

        await hooks(page).click();
        await scrollRested(page);

        await expectPanelInPlace(page, 'after the jump to the last section');
        expect(await overflow(page)).toBeLessThanOrEqual(0);
      });

      test('every select opens inside the window, and its whole list can be reached', async ({ page }) => {
        await open(page, '/settings', lang, viewport);
        const list = page.getByRole('combobox', { name: /^(Fallback model|Ersatzmodell)$/ });

        await list.scrollIntoViewIfNeeded();
        await list.click();
        const options = page.getByRole('option');
        await expect(options.first()).toBeVisible();
        await settled(page);
        expect(inside(await page.getByRole('listbox').boundingBox(), viewport).ok, 'the list is inside the window').toBe(true);

        // The list is as long as the catalog: the key that goes to its end brings the last entry into the list's own frame.
        await page.keyboard.press('End');
        await expect
          .poll(async () => {
            const frame = await page.getByRole('listbox').boundingBox();
            const last = await options.last().boundingBox();
            return frame !== null && last !== null && last.y >= frame.y && last.y + last.height <= frame.y + frame.height;
          }, { message: 'the last entry is in view' })
          .toBe(true);
        await page.keyboard.press('Escape');

        expect(await openFloating(page, viewport), 'every menu and select').toEqual([]);
      });
    });

    test.describe(`model page, Expert, ${where}`, () => {
      test('every menu, select and bubble opens inside the window', async ({ page }) => {
        await open(page, `/models/${MODEL}`, lang, viewport);

        expect(await openFloating(page, viewport)).toEqual([]);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
      });

      test('the link to the raw arguments leaves the window panel where it is', async ({ page }) => {
        await open(page, `/models/${MODEL}`, lang, viewport);
        await expectPanelInPlace(page, 'before the link');

        await page.getByRole('button', { name: RAW_LINK }).click();
        await scrollRested(page);

        await expectPanelInPlace(page, 'after the link');
      });

      test('a control the keyboard comes to is above the apply bar', async ({ page }) => {
        await open(page, `/models/${MODEL}`, lang, viewport);
        await page.locator('#main').focus();

        const hidden: string[] = [];
        for (let press = 0; press < 70; press += 1) {
          await page.keyboard.press('Tab');
          const under = await page.evaluate(() => {
            const focused = document.activeElement;
            const bar = document.getElementById('md-bar');
            // The estimate beside the page is its own sticky column; the bar covers the page's controls.
            if (focused === null || bar === null || !document.getElementById('main')?.contains(focused) || focused.closest('aside') !== null) return null;
            const box = focused.getBoundingClientRect();
            return box.bottom > bar.getBoundingClientRect().top + 1 ? (focused.getAttribute('aria-label') ?? focused.textContent).slice(0, 40) : null;
          });
          if (under !== null) hidden.push(under);
        }

        expect(hidden, 'focused controls under the apply bar').toEqual([]);
      });
    });
  }
}
