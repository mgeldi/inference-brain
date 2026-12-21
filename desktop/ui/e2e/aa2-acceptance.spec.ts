import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// Task AA2 (acceptance 2026-11-05), the owner's two findings proved in the fixture build:
//   1  Engines → Versionen: the switch "Neuere, ungetestete Versionen anbieten" answers. Right after
//      it is moved the card says what the release feed found — that it is still looking, the offer
//      with its engine and version, "Geprüft um 14:05: keine neuere Version", or that the switch
//      applies to no engine here. The description says which engines it applies to, and the Windows
//      sentence stands on Windows only.
//   2  Activity → Ereignisse and Home → Zuletzt: every row has words of its own from its kind, an
//      event that has finished does not spin, the memory event says what it did with the time it
//      took, and the daemon's internal lines (a readiness marker, the scope a process was placed in,
//      a build's own note, the port's per-request bookkeeping) are not events at all.
//
// Fixture mode, headless Chromium, `IB_E2E_PORT=28772`. Nothing here opens a window, reaches the
// daemon, port 8081 or the control socket. The review shots go to `target/agent/shots/aa2-*.png`.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

function shot(name: string): string {
  return resolve(SHOTS, `${name}.png`);
}

const WIDE = { width: 1280, height: 860 };

/** Opens a fixture page in dark German at `size` and waits until it has drawn. */
async function open(page: Page, query: string, route: string, size = WIDE): Promise<void> {
  await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&lang=de&theme=dark#${route}`);
  await ready(page);
  await settled(page);
}

const offersSwitch = (page: Page): Locator => page.getByRole('switch', { name: 'Ungetestete Versionen anbieten' });
/** The Versions card, by the title its header names. */
const versions = (page: Page): Locator => page.locator('[aria-labelledby="versions-title"]');
/** The card's answer to the switch, whichever state it is in. */
const answer = (page: Page): Locator => versions(page).locator('[data-offers-state]');
const eventsCard = (page: Page): Locator => page.locator('[aria-labelledby="activity-events"]');
const recentCard = (page: Page): Locator => page.locator('[aria-labelledby="home-recent"]');

/** Whether the box of `inner` lies wholly inside `outer`, with 1 px of grace: nothing hangs out of the card. */
function inside(inner: { x: number; y: number; width: number; height: number }, outer: { x: number; y: number; width: number; height: number }): boolean {
  return inner.x >= outer.x - 1 && inner.y >= outer.y - 1 && inner.x + inner.width <= outer.x + outer.width + 1 && inner.y + inner.height <= outer.y + outer.height + 1;
}

/** The words of `root` that are cut by their own box (a clipped line a screenshot would show). */
function clipped(root: Locator): Promise<string[]> {
  return root.evaluate((element) => {
    const cut: string[] = [];
    for (const node of element.querySelectorAll('span, p, div[data-event] > div > div')) {
      const text = node as HTMLElement;
      const words = text.textContent.trim();
      if (words === '') continue;
      if (text.scrollWidth > text.clientWidth + 1) cut.push(words.slice(0, 30));
    }
    return cut;
  });
}

test.describe('1 — the versions switch answers with what the feed found', () => {
  test('a managed engine with a newer build: the offer, named with its engine', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'scenario=ready', '/engines');
    await expect(offersSwitch(page)).toBeEnabled();
    // Off: the card describes the switch and asks the feed for nothing.
    await expect(answer(page)).toHaveCount(0);
    // The description names the engines the switch applies to.
    await expect(versions(page).getByText(/nur für die Engines/)).toBeVisible();

    await offersSwitch(page).click();
    await expect(offersSwitch(page)).toBeChecked();
    await expect(answer(page)).toHaveAttribute('data-offers-state', 'found');
    await expect(answer(page)).toContainText('Neuere Version b6912 für llama.cpp verfügbar');
    expect(await calls(page)).toContain('engines.setOffers true');
    // The answer is a line the person can read whole: inside the card, not cut by its box.
    const cardBox = await versions(page).boundingBox();
    const answerBox = await answer(page).boundingBox();
    expect(cardBox, 'the card is drawn').not.toBeNull();
    expect(answerBox, 'the answer is drawn').not.toBeNull();
    expect(inside(answerBox ?? { x: 0, y: 0, width: 0, height: 0 }, cardBox ?? { x: 0, y: 0, width: 0, height: 0 }), 'the answer lies in the card').toBe(true);
    expect(await clipped(versions(page))).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await page.screenshot({ path: shot('aa2-engines-versions-found-1280') });
  });

  test('a feed that names nothing newer: the check with its time', async ({ page }) => {
    await open(page, 'scenario=ready&offers=none', '/engines');
    await offersSwitch(page).click();
    await expect(answer(page)).toHaveAttribute('data-offers-state', 'none');
    await expect(answer(page)).toHaveText(/Geprüft um \d{2}:\d{2}: keine neuere Version/);
    // Nothing older is claimed: no offer, and no "applies to no engine" line.
    await expect(versions(page).getByText(/Neuere Version/)).toHaveCount(0);
    await expect(versions(page).getByText(/Gilt nur für Engines/)).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa2-engines-versions-none-1280') });
  });

  test('a PC with no engine Inference Brain installed: the switch says so', async ({ page }) => {
    await open(page, 'scenario=ready&facts=configured', '/engines');
    // The switch works (a feed exists) and applies to nothing here: every engine is from the configuration.
    await expect(offersSwitch(page)).toBeEnabled();
    await offersSwitch(page).click();
    await expect(answer(page)).toHaveAttribute('data-offers-state', 'noEngines');
    await expect(answer(page)).toHaveText('Gilt nur für Engines, die Inference Brain installiert hat — hier keine');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shot('aa2-engines-versions-noengines-1280') });
  });

  test('while the read is open the card says it is looking, then answers', async ({ page }) => {
    await open(page, 'scenario=ready&offers=slow', '/engines');
    await offersSwitch(page).click();
    const busy = answer(page);
    await expect(busy).toHaveAttribute('data-offers-state', 'checking');
    await expect(busy).toContainText('Sucht nach neueren Versionen');
    await expect(versions(page).locator('[aria-busy="true"]')).toHaveCount(1);
    // A busy line of the window is never a spinning state glyph of a model: the mark turns, the row's words do not.
    await expect(busy.locator('svg[data-glyph="loading"]')).toHaveCount(1);
    await page.screenshot({ path: shot('aa2-engines-versions-checking-1280') });

    await expect(answer(page)).toHaveAttribute('data-offers-state', 'found', { timeout: 5_000 });
    await expect(versions(page).locator('[aria-busy="true"]')).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });

  test('"Check now" asks for a check at once, and a click on an engine asks for one too', async ({ page }) => {
    await open(page, 'scenario=ready', '/engines');
    await offersSwitch(page).click();
    await expect(answer(page)).toHaveAttribute('data-offers-state', 'found');
    const checks = async (): Promise<number> => (await calls(page)).filter((call) => call === 'engines.checkNow').length;
    const before = await checks();

    await versions(page).getByRole('button', { name: 'Jetzt prüfen' }).click();
    await expect(answer(page)).toHaveAttribute('data-offers-state', 'found');
    expect(await checks(), 'the button asked for a check').toBeGreaterThan(before);

    const afterButton = await checks();
    await page.locator('[data-family]').first().click();
    await settled(page);
    expect(await checks(), 'a click on an engine asked for one too').toBeGreaterThan(afterButton);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });

  test('turning the switch off takes the answer away again', async ({ page }) => {
    await open(page, 'scenario=ready', '/engines');
    await offersSwitch(page).click();
    await expect(answer(page)).toHaveAttribute('data-offers-state', 'found');
    await offersSwitch(page).click();
    await expect(offersSwitch(page)).not.toBeChecked();
    await expect(answer(page)).toHaveCount(0);
  });

  test('the Windows sentence stands on Windows, the Linux sentence on Linux, never the other one', async ({ page }) => {
    await open(page, 'scenario=ready', '/engines');
    await page.locator('[data-family="vllm"]').click();
    await expect(versions(page).getByText('Unter Linux', { exact: true })).toBeVisible();
    await expect(versions(page).getByText(/lässt sich vLLM nativ installieren/)).toHaveCount(0);

    await open(page, 'scenario=ready&platform=windows', '/engines');
    await page.locator('[data-family="vllm"]').click();
    await expect(versions(page).getByText('Unter Windows', { exact: true })).toBeVisible();
    await expect(versions(page).getByText(/lässt sich vLLM nativ installieren/)).toBeVisible();
    await expect(versions(page).getByText('Unter Linux', { exact: true })).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });
});

test.describe('2 — the events a person is shown', () => {
  /** The daemon's lines of one fresh start, none of which a person is meant to read. */
  const INTERNAL = ['startup_marker', 'elapsed_ms', 'systemd scope', 'synchron', 'routed POST', 'state=restored', 'preset=balanced'];

  test('after a fresh model start every row has words, the memory row says what it did, and nothing spins', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'scenario=ready&events=start', '/activity');
    const card = eventsCard(page);
    await expect(card).toBeVisible();
    const rows = card.locator('[data-event]');
    await expect(rows.first()).toBeVisible();

    // The event that used to spin forever, now a finished row with the window's words and its figure.
    const memory = card.locator('[data-event]').filter({ hasText: 'Letztes Gespräch wiederhergestellt' });
    await expect(memory).toHaveCount(1);
    await expect(memory).toContainText('Gesprächsgedächtnis in 1,9 s');
    await expect(memory).toHaveAttribute('data-event-icon', 'info');

    // The start of a model is the green check; a warning wears the triangle.
    await expect(card.locator('[data-event-icon="ready"]')).not.toHaveCount(0);
    await expect(card.locator('[data-event-icon="warn"]')).not.toHaveCount(0);

    // No raw line of the daemon stands as an event, in a title or under one.
    const words = (await rows.allTextContents()).join('\n');
    for (const line of INTERNAL) expect(words, line).not.toContain(line);

    // An event that has finished does not spin: no loading and no restoring glyph in this list.
    await expect(card.locator('svg[data-glyph="loading"], svg[data-glyph="restoring"]')).toHaveCount(0);

    // Every row stands inside the card and no line of it is cut: the words fit the window.
    const box = await card.boundingBox();
    expect(box, 'the card is drawn').not.toBeNull();
    for (const row of await rows.all()) {
      const rowBox = await row.boundingBox();
      expect(inside(rowBox ?? { x: 0, y: 0, width: 0, height: 0 }, box ?? { x: 0, y: 0, width: 0, height: 0 }), await row.innerText()).toBe(true);
    }
    expect(await clipped(card)).toEqual([]);

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await page.screenshot({ path: shot('aa2-activity-events-1280') });
  });

  test('the start page says the same words, and shows none of the daemon\'s bookkeeping', async ({ page }) => {
    await open(page, 'scenario=ready&events=start', '/');
    const card = recentCard(page);
    await expect(card.getByText('Letztes Gespräch wiederhergestellt')).toBeVisible();
    await expect(card.getByText('Swift 1.5 IQ3_S gestartet').first()).toBeVisible();
    const words = (await card.locator('li').allTextContents()).join('\n');
    for (const line of INTERNAL) expect(words, line).not.toContain(line);
    await expect(card.locator('svg[data-glyph="loading"], svg[data-glyph="restoring"]')).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa2-home-recent-1280') });
  });

  test('the pseudo-locale, longer than German, keeps the events card whole', async ({ page }) => {
    await page.setViewportSize(WIDE);
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=ready&events=start&lang=xx&theme=dark#/activity');
    await ready(page);
    await settled(page);
    await expect(eventsCard(page).locator('[data-event]').first()).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });
});
