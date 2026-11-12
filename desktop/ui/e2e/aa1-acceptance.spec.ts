import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled } from './helpers.ts';

// Task AA1 (acceptance polish 2026-11-05), the four findings proved in the fixture build:
//   1  the sidebar resource meter is robust to a wider font (WebKitGTK renders wider than headless
//      Chromium): every number's box stands inside the card, the hardware line gives with an
//      ellipsis and a tooltip, the card stays inside the sidebar — at 240 px and in the rail.
//   2  the Models filter is the small segmented control: each segment the room of its label, no
//      stretch, the count muted 6 px behind its word, and "Braucht Aufmerksamkeit" / "Archiv"
//      stand only while they hold a row.
//   3  the "Neustart nötig" / "Beim nächsten Modellstart" badges mark a pending change: no badge
//      on load, the badge after the person changed the value, the rule itself as the row's text.
//   4  Home without a running model: the subtitle joins only the parts it has, the memory card
//      shows used / total (the daemon's `memory_used_mib`), the Connect "Modell" row shows the
//      first served name with "+N", the rest in its tooltip, and copy copies the first.
//
// Fixture mode, headless Chromium, `IB_E2E_PORT=28772`. Nothing here opens a window, reaches the
// daemon, port 8081 or the control socket. The review shots go to `target/agent/shots/aa1-*.png`.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

function shot(name: string): string {
  return resolve(SHOTS, `${name}.png`);
}

const WIDE = { width: 1280, height: 860 };
const WIDER = { width: 2000, height: 1100 };

/** Opens a fixture page in dark mode at `size` and waits until it has drawn. */
async function open(page: Page, query: string, route: string, size = WIDE): Promise<void> {
  await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#${route}`);
  await ready(page);
  await settled(page);
}

/** The wider font: a face wider than Inter (the way WebKitGTK renders) and 6 % wider letters.
 *  The `!important` on the letters beats the size utility's own tracking, as a real font override does. */
async function wideFont(page: Page, tracking = '0.06em'): Promise<void> {
  await page.addStyleTag({
    content: `aside { font-family: 'DejaVu Sans', 'Courier New', monospace; } aside, aside * { letter-spacing: ${tracking} !important; }`,
  });
  await settled(page);
}

const sidebar = (page: Page): Locator => page.getByRole('complementary');
const meter = (page: Page): Locator => sidebar(page).locator('[data-meter="resources"]');
const pool = (page: Page, which: 'GPU' | 'RAM'): Locator => meter(page).locator(`[data-meter-pool="${which}"]`);

/** A visible box: `true` when `inner` lies wholly inside `outer`, with `tol` px of grace. */
function inside(inner: { x: number; y: number; width: number; height: number }, outer: { x: number; y: number; width: number; height: number }, tol = 1): boolean {
  return (
    inner.x >= outer.x - tol &&
    inner.y >= outer.y - tol &&
    inner.x + inner.width <= outer.x + outer.width + tol &&
    inner.y + inner.height <= outer.y + outer.height + tol
  );
}

/** Every visible text element of the meter card as `what: outside-the-card?` — empty is clean. */
async function outsideCard(card: Locator): Promise<string[]> {
  if ((await card.boundingBox()) === null) throw new Error('the meter card is not drawn');
  // The card and its texts are measured in one frame: a loan that arrives in between moves both.
  return card.evaluate((element) => {
    const bounds = element.getBoundingClientRect();
    const bad: string[] = [];
    const isInside = (r: DOMRect): boolean =>
      r.left >= bounds.x - 1 && r.top >= bounds.y - 1 && r.right <= bounds.x + bounds.width + 1 && r.bottom <= bounds.y + bounds.height + 1;
    for (const node of element.querySelectorAll('span, p, b, i')) {
      const el = node as HTMLElement;
      if (el.classList.contains('sr-only') || el.closest('.sr-only') !== null) continue; // screen-reader boxes clip to 1 px
      const style = getComputedStyle(el);
      if (style.display === 'none' || style.visibility === 'hidden') continue;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 && rect.height === 0) continue;
      if (!isInside(rect)) bad.push(`${el.getAttribute('data-meter-pool') ?? ''} ${el.textContent.slice(0, 24)}`.trim());
    }
    return bad;
  });
}

test.describe('1 — the meter is built for wider fonts than the headless one', () => {  for (const size of [WIDE, WIDER]) {
    const tag = size === WIDE ? '1280' : '2000';

    test(`every number and the hardware line stay inside the card at 240 px of sidebar, in German, normal and wide (${tag})`, async ({ page }) => {
      await open(page, 'scenario=ready&lang=de', '/', size);
      await expect(meter(page)).toBeVisible();
      expect((await sidebar(page).boundingBox())?.width).toBeCloseTo(240, 0);
      const normal = await outsideCard(meter(page));
      expect(normal, 'normal font').toEqual([]);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shot(`aa1-sidebar-normal-${tag}`) });

      await wideFont(page);
      const wide = await outsideCard(meter(page));
      expect(wide, 'wide font').toEqual([]);
      // The numbers, not the label, keep the line: each pool shows its full figure.
      await expect(pool(page, 'GPU').locator('[data-meter-value="used"]')).toContainText('17,0 / 32,0 GB');
      await expect(pool(page, 'RAM').locator('[data-meter-value="used"]')).toContainText('57,1 / 93,6 GB');
      // Side by side when they fit, stacked (label line, numbers right-aligned below) when they do
      // not: the numbers' right edge holds the card's content edge either way.
      const cardBox = await meter(page).boundingBox();
      if (cardBox === null) throw new Error('the meter card is not drawn');
      for (const which of ['GPU', 'RAM'] as const) {
        const value = pool(page, which).locator('[data-meter-value="used"]');
        const box = await value.boundingBox();
        if (box === null) throw new Error(`${which} shows no numbers`);
        expect(box.x + box.width, `${which} numbers keep the card's right edge`).toBeCloseTo(cardBox.x + cardBox.width - 13, 0);
        const label = pool(page, which).locator('span.truncate').first();
        const labelBox = await label.boundingBox();
        if (labelBox === null) throw new Error(`${which} shows no label`);
        // A stacked label keeps its own line: the numbers sit below it, never on top of it.
        if (labelBox.y < box.y) expect(box.y - (labelBox.y + labelBox.height)).toBeGreaterThanOrEqual(0);
      }
      // The hardware line wraps rather than cuts (owner, rc13): the card's name takes two lines at
      // most and ends in an ellipsis only past them; the whole line names itself on hover. It is
      // never cut mid-glyph by the card edge.
      const hardware = meter(page).locator('[data-hardware-line]');
      await expect(hardware).toHaveCount(1);
      await expect(hardware.locator('> span').first()).toHaveCSS('-webkit-line-clamp', '2');
      expect(await hardware.getAttribute('title')).toContain('NVIDIA GeForce RTX 5090');
      // (The containment check above keeps the line inside the card in this font; the next test
      // drives the text past the edge and proves the clamp, not the card edge, is the cutter.)
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shot(`aa1-sidebar-wide-${tag}`) });
    });
  }

  test('a wide font keeps the names inside the card, cut only by their clamp, never mid-glyph by the card edge', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de', '/', WIDE);
    // Past the mandated 0.06 em: a font so wide that the hardware line cannot stand on one line.
    await wideFont(page, '0.25em');
    const hardware = meter(page).locator('[data-hardware-line]');
    const state = await hardware.evaluate((el) => {
      const name = el.querySelector<HTMLElement>('[data-hardware-gpu]');
      if (name === null) throw new Error('no [data-hardware-gpu]');
      const lineHeight = Number.parseFloat(getComputedStyle(name).lineHeight);
      return {
        nameLines: Math.round(name.clientHeight / lineHeight),
        clamp: getComputedStyle(name).webkitLineClamp,
      };
    });
    // The card has a line of its own since rc15, so with this font it may stand whole; what holds
    // either way is the clamp and the card's edge.
    expect(state.nameLines).toBeLessThanOrEqual(2);
    expect(state.clamp).toBe('2');
    // Nothing hangs past the card, and the page does not scroll sideways.
    expect(await outsideCard(meter(page))).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa1-sidebar-overflow-wide') });
  });

  test('the pseudo-locale, longer than German, also finds no cut number', async ({ page }) => {
    await open(page, 'scenario=ready&lang=xx', '/', WIDE);
    await wideFont(page);
    expect(await outsideCard(meter(page))).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });

  test('the tight reading keeps its line and its number inside the card, wide', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de', '/', WIDE);
    await wideFont(page);
    // Other programs fill the card beside a small model: the reading the meter calls tight (the
    // model's own part never is one).
    await page.evaluate(() => {
      const fixture = Reflect.get(window, 'ibFixture') as {
        dashboard(): Promise<{ gpu: Record<string, unknown>; sampled_at_ms: number }>;
        push(event: unknown): void;
      };
      void fixture.dashboard().then((dashboard) => {
        Object.assign(dashboard.gpu, { memory_used_mib: 31_744, memory_free_mib: 1_024, model_memory_mib: 512 });
        dashboard.sampled_at_ms = Date.now();
        fixture.push({ kind: 'dashboard', dashboard });
      });
    });
    await expect(pool(page, 'GPU')).toContainText('Knapp: nur noch 1,0 GB frei');
    expect(await outsideCard(meter(page))).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa1-sidebar-tight-wide') });
  });

  test('the rail, at 56 px, holds its bars and its short words with the wide font', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de', '/', { width: 940, height: 860 });
    await wideFont(page);
    const card = meter(page);
    expect((await card.boundingBox())?.width).toBeCloseTo(40, 0);
    expect(await outsideCard(card)).toEqual([]);
    // The rail's bars: 28 px, wholly inside the 40 px card; the numbers live in the tooltip.
    for (const bar of await card.locator('[role="img"]').all()) {
      const box = await bar.boundingBox();
      const cardBox = await card.boundingBox();
      expect(box, 'the bar is drawn').not.toBeNull();
      expect(inside(box ?? { x: 0, y: 0, width: 0, height: 0 }, cardBox ?? { x: 0, y: 0, width: 0, height: 0 }), 'the bar is inside the card').toBe(true);
      expect(box?.width).toBeLessThanOrEqual(28 + 1);
    }
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa1-sidebar-rail-wide') });
  });

  // SB1: the lent card's third part and the longer legend ("Modell / Verliehen / Andere Apps") must
  // not push anything out of the card, in German and with the wide font, at the large UI size.
  for (const [size, uiSize] of [[WIDE, 'standard'], [WIDER, 'standard'], [WIDE, 'large'], [WIDER, 'large']] as const) {
    const tag = `${size === WIDE ? '1280' : '2000'}${uiSize === 'large' ? '-large' : ''}`;
    test(`a lent card keeps its bar, its legend and its numbers inside the card, German, normal and wide (${tag})`, async ({ page }) => {
      await open(page, `scenario=borrower&lang=de&size=${uiSize}`, '/', size);
      await expect(pool(page, 'GPU').locator('[data-meter-loan]')).toHaveCount(1);
      expect(await outsideCard(meter(page)), 'normal font').toEqual([]);
      await page.screenshot({ path: shot(`sb1-aa1-normal-${tag}`) });

      await wideFont(page);
      expect(await outsideCard(meter(page)), 'wide font').toEqual([]);
      await wideFont(page, '0.25em');
      expect(await outsideCard(meter(page)), 'wider font').toEqual([]);
      await expect(pool(page, 'GPU').locator('[data-meter-value="used"]')).toContainText('27,3 / 32,0 GB');
      // The bar is wholly inside its track: the three parts and their gaps never outgrow it.
      const parts = await pool(page, 'GPU').locator('[role="img"]').evaluate((bar) => {
        const track = bar.getBoundingClientRect();
        return [...bar.children].map((child) => {
          const box = child.getBoundingClientRect();
          return { left: box.left - track.left, right: track.right - box.right };
        });
      });
      expect(parts.length).toBe(3);
      for (const part of parts) {
        expect(part.left).toBeGreaterThanOrEqual(-0.5);
        expect(part.right).toBeGreaterThanOrEqual(-0.5);
      }
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shot(`sb1-aa1-wide-${tag}`) });
    });
  }

  test('the lent card’s loan holds in the rail, at 56 px, with the wide font', async ({ page }) => {
    await open(page, 'scenario=borrower&lang=de', '/', { width: 940, height: 860 });
    await wideFont(page);
    const card = meter(page);
    expect((await card.boundingBox())?.width).toBeCloseTo(40, 0);
    await expect(pool(page, 'GPU').locator('[data-meter-loan]')).toHaveCount(1);
    expect(await outsideCard(card)).toEqual([]);
    for (const bar of await card.locator('[role="img"]').all()) {
      const box = await bar.boundingBox();
      const cardBox = await card.boundingBox();
      expect(box, 'the bar is drawn').not.toBeNull();
      expect(inside(box ?? { x: 0, y: 0, width: 0, height: 0 }, cardBox ?? { x: 0, y: 0, width: 0, height: 0 }), 'the bar is inside the card').toBe(true);
      expect(box?.width).toBeLessThanOrEqual(28 + 1);
    }
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('sb1-aa1-rail-wide') });
  });

  test('the lent card stays clean for axe with the wide font, in German', async ({ page }) => {
    await open(page, 'scenario=borrower&lang=de', '/', WIDE);
    await wideFont(page);
    expect(await seriousViolations(page)).toEqual([]);
  });

  test('the meter stays clean for axe with the wide font, in German', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de', '/', WIDE);
    await wideFont(page);
    expect(await seriousViolations(page)).toEqual([]);
  });
});

const chips = (page: Page): Locator => page.getByRole('tablist', { name: 'Filter' });
const row = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);

/** One filter segment as geometry: its box, its padding, and the gap between label and count. */
function segmentGeometry(tab: Locator): Promise<{ readonly width: number; readonly height: number; readonly y: number; readonly pad: number; readonly gap: number }> {
  return tab.evaluate((element) => {
    const box = element.getBoundingClientRect();
    const count = element.querySelector('span.tabular-nums');
    if (count === null) throw new Error('the segment carries no count');
    const label = [...element.childNodes].find((node) => node.nodeType === Node.TEXT_NODE && (node.textContent ?? '').trim() !== '');
    const range = document.createRange();
    if (label !== undefined) range.selectNodeContents(label);
    const labelRight = label === undefined ? box.left : range.getBoundingClientRect().right;
    return {
      width: box.width,
      height: box.height,
      y: box.top,
      pad: parseFloat(getComputedStyle(element).paddingLeft),
      gap: count.getBoundingClientRect().left - labelRight,
    };
  });
}

test.describe('2 — the Models filter is the segmented control, and empty filters are not offered', () => {
  test('"Archiv" stands only while it holds a card, "Braucht Aufmerksamkeit" only while it does', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de', '/models');
    await expect(chips(page).getByRole('tab', { name: /Alle/ })).toBeVisible();
    await expect(chips(page).getByRole('tab', { name: /Startbereit/ })).toBeVisible();
    // The ready scenario: two rows need attention, no card is archived.
    await expect(chips(page).getByRole('tab', { name: /Braucht Aufmerksamkeit/ })).toBeVisible();
    await expect(chips(page).getByRole('tab', { name: /Archiv/ })).toHaveCount(0);

    await open(page, 'scenario=archived&lang=de', '/models');
    await expect(chips(page).getByRole('tab', { name: /Archiv/ })).toBeVisible();
    await expect(chips(page).getByRole('tab', { name: /Archiv/ })).toContainText('3');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });

  test('the segments take the room of their labels: no stretch, the count sits 6 px behind its word', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de', '/models');
    const tabs = chips(page).getByRole('tab');
    await expect(tabs).toHaveCount(3);
    const geometry = [];
    for (const tab of await tabs.all()) geometry.push(await segmentGeometry(tab));

    // No equal-width stretch: a longer label makes a wider segment, in order.
    const [alle, startbereit, attention] = geometry;
    if (alle === undefined || startbereit === undefined || attention === undefined) throw new Error('the filter does not hold its three segments');
    expect(alle.width).toBeLessThan(startbereit.width);
    expect(startbereit.width).toBeLessThan(attention.width);
    // The control is one line of even segments with one padding; the count hugs its label.
    expect(Math.max(...geometry.map((g) => g.height)) - Math.min(...geometry.map((g) => g.height))).toBeLessThan(1);
    expect(Math.max(...geometry.map((g) => g.y)) - Math.min(...geometry.map((g) => g.y))).toBeLessThan(1);
    for (const g of geometry) {
      expect(g.pad).toBeCloseTo(8, 0); // the sm segment: 8 px of side padding
      expect(g.gap).toBeLessThanOrEqual(7); // 6 px from the label, never the stretch of a select box
    }
    // The whole control stays inside the page.
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa1-models-filter-1280') });
    await page.setViewportSize(WIDER);
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa1-models-filter-2000') });
  });
});

test.describe('3 — a badge stands for the pending change, not for the row', () => {
  test('no badge on load; the rule as the row\'s text; the badge after the change and kept', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de&mode=expert', '/settings');
    const gateway = page.locator('section#gateway');
    await gateway.scrollIntoViewIfNeeded();
    await settled(page);
    const dwell = row(page, 'gateway-dwell');
    const port = row(page, 'gateway-port');

    // On load: the rule is plain text, and no badge claims a pending change.
    await expect(dwell.locator('[data-when-applies]')).toHaveText('Wirkt nach einem Neustart des Hintergrunddienstes.');
    await expect(port.locator('[data-when-applies]')).toHaveText('Wirkt beim nächsten Start eines Modells.');
    await expect(dwell.getByText('Neustart nötig')).toHaveCount(0);
    await expect(port.getByText('Beim nächsten Modellstart')).toHaveCount(0);
    await page.screenshot({ path: shot('aa1-settings-gateway-before-1280') });

    // The person changes the dwell: from now on the badge marks this row's change as pending.
    const field = dwell.getByRole('textbox');
    await field.fill('45');
    await field.press('Enter');
    await expect(dwell).toContainText('Gespeichert. Wirkt nach einem Neustart des Hintergrunddienstes.');
    await expect(dwell.getByText('Neustart nötig')).toBeVisible();
    // The untouched rows of the same kind stay clean; the port row never shows the restart badge.
    await expect(row(page, 'gateway-per-minute').getByText('Neustart nötig')).toHaveCount(0);
    await expect(port.getByText('Neustart nötig')).toHaveCount(0);
    await page.screenshot({ path: shot('aa1-settings-gateway-after-1280') });

    await page.setViewportSize(WIDER);
    await settled(page);
    await gateway.scrollIntoViewIfNeeded();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa1-settings-gateway-after-2000') });
  });
});

test.describe('4 — Home when no model runs', () => {
  test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

  /** Rewrites the model row the stopped page is about, as a daemon answer would. */
  async function rewriteRow(page: Page, changes: Record<string, string>): Promise<void> {
    await page.evaluate((patch) => {
      const fixture = Reflect.get(window, 'ibFixture') as {
        dashboard(): Promise<Record<string, unknown>>;
        push(event: unknown): void;
      };
      void fixture.dashboard().then((dashboard) => {
        const models = dashboard.models as { models: { key: string; display_name: string; quant: string; alias: string }[] };
        const row = models.models.find((candidate) => candidate.key === 'aster-35b-a3b');
        if (row !== undefined) Object.assign(row, patch);
        dashboard.sampled_at_ms = Date.now();
        fixture.push({ kind: 'dashboard', dashboard });
      });
    }, changes);
  }

  test('the subtitle joins only the parts it has — no empty part between two dots', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&lang=de', '/');
    const sub = page.locator('.ib-strip-sub');
    await expect(sub).toHaveText('Q4_K_XL · 35B-A3B · 256K Kontext · llama.cpp');

    // A name that carries no parameter size: the part is left out, and no double dot stands in it.
    await rewriteRow(page, { display_name: 'Aurora Scout', quant: 'IQ3_S' });
    await expect(sub).toHaveText('IQ3_S · 256K Kontext · llama.cpp');
    expect((await sub.textContent()) ?? '').not.toContain(' · · ');
  });

  test('the memory card shows the used figure beside the installed one', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&lang=de', '/');
    // The daemon says 56 422 MiB of 94 208 used; the meter above draws the same numbers.
    await expect(page.locator('[data-ram-install]')).toHaveText('55,1 / 92,0 GB');
    await page.screenshot({ path: shot('aa1-home-notloaded-1280') });
  });

  test('the Modell row shows the first served name, counts the rest, and copies the first', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&lang=de', '/');
    await rewriteRow(page, { alias: 'aster-35b-a3b,aster-fast,aster-256k' });

    const card = page.locator('[aria-labelledby="home-connect"]');
    const value = card.getByText('aster-35b-a3b');
    await expect(value).toContainText('+2');
    expect(await value.getAttribute('title')).toBe('Wird auch so angenommen: aster-35b-a3b, aster-fast, aster-256k');
    // Copy copies the name a client should send, not the list.
    await card.getByRole('button', { name: 'Modellnamen kopieren' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('aster-35b-a3b');
  });

  test('the whole page holds at 2000 x 1100, for the review', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&lang=de', '/', WIDER);
    await expect(page.locator('[data-ram-install]')).toHaveText('55,1 / 92,0 GB');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa1-home-notloaded-2000') });
  });
});
