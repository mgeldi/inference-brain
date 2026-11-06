import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Page } from '@playwright/test';

import { overflow, ready, watch } from './helpers.ts';

// Task UI7: the memory card's three bars on one scale (owner feedback F7) and a layout that uses a
// wide window (F8). The window the owner runs is Wayland full screen, about 2000 px across; the
// centred 1260 px column left some 700 px of nothing on almost every page.
//
// The spec asserts the wide shape — three columns on the start page, four model cards in a row, the
// page column at its wide 1680 px, the model page split three to two, the settings sections within
// a readable column, no card over another, no overflow — and that the same pages at 1280 x 860 keep
// the shape they have always had, which is what the existing e2e screenshots are taken at. Fixture
// mode, headless Chromium: no daemon, no port, no window. The brief's shots go to
// `target/agent/shots/ui7-*.png`.

const PORT = process.env.IB_E2E_PORT ?? '4317';
const ORIGIN = `http://127.0.0.1:${PORT}`;

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

const WIDE = { width: 2000, height: 1100 };
const PLAIN = { width: 1280, height: 860 };

/** One bar of the memory card: its accessible summary, its track width, and each segment's width. */
interface Rail {
  readonly label: string;
  readonly width: number;
  readonly parts: readonly number[];
}

/** `[x, y, width, height]` of a drawn box. */
type Box = readonly [number, number, number, number];

/** The brief's shot: `target/agent/shots/ui7-<what>-<width>-<lang>.png`. */
async function shot(page: Page, what: string, width: number, lang: string): Promise<void> {
  await page.screenshot({ path: resolve(SHOTS, `ui7-${what}-${String(width)}-${lang}.png`) });
}

/** Opens the fixture page (route `route`) in dark theme at `viewport`, and waits until the app has drawn. */
async function open(page: Page, query: string, viewport: { readonly width: number; readonly height: number }, route = ''): Promise<void> {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#${route}`);
  await ready(page);
}

/** The left edge of a start-page card, by the id of the title its `aria-labelledby` names.
 *  `NaN` when it is not drawn, which makes every comparison on it fail out loud. */
async function cardLeft(page: Page, id: string): Promise<number> {
  return (await page.locator(`[aria-labelledby="${id}"]`).first().boundingBox())?.x ?? Number.NaN;
}

/** The right edge of the same card: a column beside it starts past it, not under it. */
async function cardRight(page: Page, id: string): Promise<number> {
  const box = await page.locator(`[aria-labelledby="${id}"]`).first().boundingBox();
  return box === null ? Number.NaN : box.x + box.width;
}

/** How many model cards share the top of the first row. */
async function cardsInFirstRow(page: Page): Promise<number> {
  const cards = page.locator('.ib-model-cards > li');
  await expect(cards.first(), 'the cards are drawn').toBeVisible();
  return await cards.evaluateAll((items) => {
    const first = items[0];
    if (first === undefined) return 0;
    const top = Math.round(first.getBoundingClientRect().top);
    return items.filter((item) => Math.round(item.getBoundingClientRect().top) === top).length;
  });
}

/** The width of the page column itself, gutters included; `NaN` when it is not drawn. */
async function pageFrameWidth(page: Page): Promise<number> {
  return (await page.locator('.ib-page-frame').first().boundingBox())?.width ?? Number.NaN;
}

/** The column widths the browser resolved for a grid, per matching grid. */
async function gridTracks(page: Page, selector: string): Promise<number[][]> {
  const grids = page.locator(selector);
  await expect(grids.first(), `${selector} is drawn`).toBeVisible();
  const raw = await grids.evaluateAll((items) => items.map((item) => getComputedStyle(item).gridTemplateColumns));
  console.log(`${selector}: ${raw.join(' | ')}`);
  return raw.map((text) => text.split(' ').map(parseFloat));
}

/** The rails of the memory card: each bar's accessible summary and the width of every segment. */
async function bars(page: Page): Promise<Rail[]> {
  const rails = page.locator('[aria-labelledby="home-memory"] [role="img"]');
  await expect(rails.first(), 'the card draws a bar').toBeVisible();
  return await rails.evaluateAll<Rail[]>((rails) =>
    rails.map((rail) => ({
      label: rail.getAttribute('aria-label') ?? '',
      width: Math.round(rail.getBoundingClientRect().width),
      parts: [...rail.children].filter((child) => child.tagName === 'I').map((part) => part.getBoundingClientRect().width),
    })),
  );
}

/** How close `px` of the shared track comes to `mib` of the scale the three bars share. */
/** How far a segment of `px` on a rail of `railPx` is from `mib` of a pool of `poolMib`: 1 is exact. */
function share(railPx: number, px: number, mib: number, poolMib: number): number {
  return px / railPx / (mib / poolMib);
}

/** The boxes of a page's cards, for the overlap check. */
async function cardBoxes(page: Page): Promise<Box[]> {
  const boxes = await page
    .locator('main section[class*="rounded-xl"], .ib-model-cards > li')
    .evaluateAll<Box[]>((items) =>
      items
        .map((item) => {
          const box = item.getBoundingClientRect();
          return [box.x, box.y, box.width, box.height] as Box;
        })
        .filter((box) => box[2] > 40),
    );
  expect(boxes.length, 'the page draws its cards').toBeGreaterThan(0);
  return boxes;
}

/** The area two boxes share, in square pixels; 2 px of slack is nothing. */
function shared(a: Box, b: Box): number {
  const x = Math.min(a[0] + a[2], b[0] + b[2]) - Math.max(a[0], b[0]);
  const y = Math.min(a[1] + a[3], b[1] + b[3]) - Math.max(a[1], b[1]);
  return x > 2 && y > 2 ? x * y : 0;
}

/** Whether `outer` holds `inner` whole. */
function holds(outer: Box, inner: Box): boolean {
  return (
    outer[0] <= inner[0] &&
    outer[1] <= inner[1] &&
    outer[0] + outer[2] >= inner[0] + inner[2] &&
    outer[1] + outer[3] >= inner[1] + inner[3]
  );
}

/** The pairs of boxes that cover each other, in words. */
function overlaps(boxes: readonly Box[]): string[] {
  const found: string[] = [];
  for (let i = 0; i < boxes.length; i += 1) {
    for (let j = i + 1; j < boxes.length; j += 1) {
      const a = boxes[i];
      const b = boxes[j];
      if (a === undefined || b === undefined) continue;
      // A box that holds the other (a list row around its card, a dialog over its panel) is by
      // design; two cards of the page covering each other is not.
      if (!holds(a, b) && !holds(b, a) && shared(a, b) > 0) found.push(`${JSON.stringify(a)} and ${JSON.stringify(b)}`);
    }
  }
  return found;
}

test('the start page stands in three columns in a 2000 px window', async ({ page }) => {
  const seen = await watch(page, ORIGIN);
  await open(page, 'scenario=strata&lang=en', WIDE);

  const connect = await cardLeft(page, 'home-connect');
  const memory = await cardLeft(page, 'home-memory');
  const recent = await cardLeft(page, 'home-recent');
  const memoryRight = await cardRight(page, 'home-memory');
  // Three columns: the rail's first card (Memory) starts right of the main column, and Recent
  // starts right of the whole memory column, not under it.
  expect(memory, 'Memory stands beside the main column').toBeGreaterThan(connect);
  expect(recent, 'Recent stands in a third column').toBeGreaterThan(memoryRight);

  // The column grew: 1680 px of page in a 2000 px window, the gutters kept.
  const frame = await pageFrameWidth(page);
  expect(frame, 'the page column is at its wide width').toBeLessThanOrEqual(1680);
  expect(frame, 'the page column uses the window').toBeGreaterThanOrEqual(1600);
  expect(await overflow(page), 'no horizontal overflow').toBeLessThanOrEqual(0);

  // F7: the card names the three places and shows the part of the Strata model that stays on the
  // disk. AA4: for this model the daemon measured the mapping, so the row's name says what it is —
  // read when needed — and the older name of the arithmetic stands nowhere.
  // The sidebar's meter names the pools by the same words, so the card's own names are read inside
  // the page's content.
  await expect(page.locator('#main').getByText('On disk, read when needed')).toBeVisible();
  await expect(page.locator('#main').getByText('On disk, streamed')).toHaveCount(0);
  await expect(page.locator('#main').getByText('System memory')).toBeVisible();
  await shot(page, 'home', WIDE.width, 'en');
  expect(seen.problems, seen.problems.join('\n')).toEqual([]);
  expect(seen.foreign, seen.foreign.join('\n')).toEqual([]);
});

test('the memory card draws each bar on its own scale', async ({ page }) => {
  // Owner, rc13: a shared scale drew a card that was all but full as a third of a bar. Each bar's
  // full width is now its own place: the card's 32 GiB, the PC's 92 GiB, the 46 GiB mapped.
  await open(page, 'scenario=strata&lang=en', WIDE);
  const rails = await bars(page);
  const named = (wanted: string): Rail | undefined => rails.find((rail) => rail.label.includes(wanted));
  const gpu = named('GPU memory in use');
  const ram = named('of system memory in use');
  // AA4: the strata fixture answers the kernel's mapping figures, so this bar is the measured one —
  // 12.4 GiB of the 46 GiB the engine has mapped, not the 8 GiB the file's size would leave.
  const disk = named('stand on the disk');
  expect(gpu, `the card has a GPU bar: ${rails.map((rail) => rail.label).join(' | ')}`).toBeDefined();
  expect(ram, 'the card has a system memory bar').toBeDefined();
  expect(disk, 'the card has a disk bar').toBeDefined();
  console.log(`bars:\n${rails.map((rail) => `  ${rail.label} = ${rail.width.toFixed(1)} px [${rail.parts.map((px) => px.toFixed(1)).join(' + ')}]`).join('\n')}`);
  expect(share(gpu?.width ?? Number.NaN, gpu?.parts[0] ?? Number.NaN, 29_696, 32_768), 'the model is 29 of the card\'s 32 GiB').toBeCloseTo(1, 1);
  expect(share(ram?.width ?? Number.NaN, ram?.parts[0] ?? Number.NaN, 49_152, 94_208), 'the model is 48 of the PC\'s 92 GiB').toBeCloseTo(1, 1);
  expect(share(disk?.width ?? Number.NaN, disk?.parts[0] ?? Number.NaN, 12_698, 47_104), 'the disk part is 12.4 of the 46 GiB mapped').toBeCloseTo(1, 1);

  // No bar runs past the card that holds it.
  const right = await cardRight(page, 'home-memory');
  const past = await page
    .locator('[aria-labelledby="home-memory"] [role="img"]')
    .evaluateAll((rails, right) => rails.filter((rail) => rail.getBoundingClientRect().right > right + 1).length, right);
  expect(past, 'no bar runs past the card').toBe(0);
});

test('the model list shows four cards in a row in a 2000 px window', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&view=cards', WIDE, '/models');
  expect(await cardsInFirstRow(page), 'four cards in the first row').toBe(4);
  expect(await overflow(page), 'no horizontal overflow').toBeLessThanOrEqual(0);
  await shot(page, 'models', WIDE.width, 'en');
});

test('the model page splits three to two and Settings keeps one readable column', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&mode=expert', WIDE, '/models/aster-35b-a3b');
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  const tracks = await gridTracks(page, '.ib-detail-columns');
  const columns = tracks.find((track) => track.length === 2);
  expect(columns, `the model page has two columns: ${JSON.stringify(tracks)}`).toBeDefined();
  const main = columns?.[0] ?? Number.NaN;
  const side = columns?.[1] ?? Number.NaN;
  console.log(`model page columns: ${String(Math.round(main))} / ${String(Math.round(side))} px`);
  expect(main / (main + side), 'the settings column is about three fifths of the page').toBeCloseTo(0.6, 1);
  expect(await overflow(page), 'no horizontal overflow').toBeLessThanOrEqual(0);
  await shot(page, 'detail', WIDE.width, 'en');

  await open(page, 'scenario=ready&lang=en&mode=expert', WIDE, '/settings');
  const settings = (await gridTracks(page, '.ib-settings-columns')).find((track) => track.length === 2);
  expect(settings, 'the settings page has its nav column and its sections').toBeDefined();
  const sections = settings?.[1] ?? Number.NaN;
  console.log(`settings columns: ${(settings ?? []).map((px) => String(Math.round(px))).join(' / ')} px`);
  expect(sections, 'the sections column stays within the reading width').toBeLessThanOrEqual(1100);
  expect(await pageFrameWidth(page), 'the page column grew').toBeGreaterThanOrEqual(1600);
  expect(await overflow(page), 'no horizontal overflow').toBeLessThanOrEqual(0);
  await shot(page, 'settings', WIDE.width, 'en');
});

test('a model that stands whole on the card has no disk row, and the German card says its names', async ({ page }) => {
  await open(page, 'scenario=resident&lang=en', WIDE);
  await expect(page.locator('[aria-labelledby="home-memory"]')).toBeVisible();
  await expect(page.getByRole('img', { name: /of system memory in use/ })).toBeVisible();
  // The file is smaller than what the card and the memory together hold: the row is absent, not zero.
  await expect(page.getByRole('img', { name: /streams from the disk/ })).toHaveCount(0);
  await expect(page.getByText('On disk, streamed')).toHaveCount(0);

  await open(page, 'scenario=strata&lang=de', WIDE);
  // The same model in German: the measured row (AA4), named and spoken with its own words.
  await expect(page.locator('#main').getByText('Auf der Platte, bei Bedarf gelesen')).toBeVisible();
  await expect(page.locator('#main').getByText('Arbeitsspeicher')).toBeVisible();
  await expect(page.getByRole('img', { name: /stehen auf der Platte und werden bei Bedarf gelesen/ })).toBeVisible();
});

for (const lang of ['en', 'de'] as const) {
  test(`no card covers another on the wide pages in ${lang}`, async ({ page }) => {
    for (const viewport of [WIDE, PLAIN]) {
      for (const route of ['', '/models', '/settings']) {
        await open(page, `scenario=strata&lang=${lang}&view=cards&mode=expert`, viewport, route);
        // Settings is a screen whose code arrives when the page is opened: the boxes are only worth
        // reading once it stands.
        if (route === '/settings') await expect(page.locator('#hooks')).toBeVisible();
        const where = route === '' ? 'Home' : route;
        expect(overlaps(await cardBoxes(page)), `${where} at ${String(viewport.width)} px in ${lang}`).toEqual([]);
        expect(await overflow(page), `${where} at ${String(viewport.width)} px in ${lang} has no horizontal overflow`).toBeLessThanOrEqual(0);
      }
    }
  });
}

for (const lang of ['en', 'de'] as const) {
  test(`the four pages are shot at 2000 x 1100 and 1280 x 860 in ${lang}`, async ({ page }) => {
    for (const viewport of [WIDE, PLAIN]) {
      await open(page, `scenario=strata&lang=${lang}`, viewport);
      await expect(page.locator('[aria-labelledby="home-memory"]')).toBeVisible();
      await shot(page, 'home', viewport.width, lang);
      await open(page, `scenario=ready&lang=${lang}&view=cards`, viewport, '/models');
      await expect(page.locator('.ib-model-cards > li').first()).toBeVisible();
      await shot(page, 'models', viewport.width, lang);
      // The preview behind the rail answers on its own clock: a shot taken before it settles shows
      // a page that is still loading, which is no view to review.
      await open(page, `scenario=ready&lang=${lang}&mode=expert`, viewport, '/models/aster-35b-a3b');
      await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
      await shot(page, 'detail', viewport.width, lang);
      await open(page, `scenario=ready&lang=${lang}&mode=expert`, viewport, '/settings');
      await expect(page.locator('.ib-settings-columns').last()).toBeVisible();
      await shot(page, 'settings', viewport.width, lang);
    }
  });
}

test('a 1280 px window keeps the shape it has always had', async ({ page }) => {
  await open(page, 'scenario=strata&lang=en', PLAIN);
  const connect = await cardLeft(page, 'home-connect');
  const memory = await cardLeft(page, 'home-memory');
  const recent = await cardLeft(page, 'home-recent');
  // Two columns: the rail's cards stand under each other, and the page column is the 1260 px one.
  expect(memory, 'Memory stands beside the main column').toBeGreaterThan(connect);
  expect(recent, 'Recent stands under Memory in the rail').toBeCloseTo(memory, 0);
  expect(await pageFrameWidth(page)).toBeLessThanOrEqual(1260);

  await open(page, 'scenario=ready&lang=en&view=cards', PLAIN, '/models');
  expect(await cardsInFirstRow(page), 'three cards in the first row, as before').toBe(3);
  expect(await overflow(page), 'no horizontal overflow').toBeLessThanOrEqual(0);
});
