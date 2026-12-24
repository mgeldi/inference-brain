// The speed figures that mean what a person reads. Fixture mode, headless Chromium at the
// brief's 1280 x 860, dark, German (English for the words). Nothing here reaches the network, the
// daemon or port 8081.
//
//   A1  Activity of a machine whose context is 99,9 % cache (`?requests=agent`): the hero is the
//       engine's per-request decode speed at the depth it was measured at; the prompt figure is the
//       real reading speed of the new tokens; the two lines beside it say how small that new part is
//       and how much of the prompt came from the cache.
//   A2  the chart draws one dot per request: the points it shows are exactly the requests of the
//       range, in the five-minute range and over the hour, and the count of a range that reaches the
//       end of the kept list is a floor, said as one.
//   A3  Home: the strip's tokens/s and the speed card read the same requests, at the same depth, in
//       German.
//   A4  an engine that reports nothing per request (`?requests=off`) keeps the 5-second samples and
//       calls the figure a throughput.
//   A5  the same page in English: the words, and no layout that sticks out.
//
// The brief's shots go to `target/agent/shots/aa6-<name>.png`.

import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

/** The brief's shot: `target/agent/shots/aa6-<name>.png`. */
async function shot(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: resolve(SHOTS, `aa6-${name}.png`) });
}

test.use({ viewport: { width: 1280, height: 860 } });

/** The agent's traffic: 300K context, 99,9 % cache, ~160 new tokens, 145-238 tokens/s per request. */
const AGENT = 'scenario=ready&requests=agent';

const card = (page: Page, name: 'activity-speed' | 'home-speed'): Locator => page.locator(`section[aria-labelledby="${name}"]`);

/** Opens one page of the fixture build in the brief's window, dark, in `lang`. */
async function open(page: Page, query: string, screen: 'home' | 'activity', lang: 'de' | 'en' = 'de'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark&lang=${lang}#${screen === 'activity' ? '/activity' : '/'}`);
  await ready(page);
  await expect(card(page, `${screen}-speed`)).toBeVisible();
  await settled(page);
}

/** Chooses a range of the Activity speed card and waits for the charts to follow. */
async function chooseRange(page: Page, id: 'm5' | 'h1'): Promise<void> {
  const button = page.locator(`[role="radiogroup"] button[role="radio"][value="${id}"]`);
  await button.click();
  await expect(button).toBeChecked();
  await settled(page);
}

/** The number of one figure of the card ("Anfragen 232+"), as a number. The `+` of a capped count is not part of it. */
async function figureNumber(card: Locator, label: RegExp): Promise<number> {
  const text = await card.locator('p > span').filter({ hasText: label }).first().innerText();
  const digits = text.replace(/[^\d]/g, '');
  expect(digits, text).not.toBe('');
  return Number(digits);
}

/** What the chart drew: the number of visible points, and the highest of them. */
async function drawn(page: Page): Promise<{ samples: number; highest: number }> {
  const host = page.locator('[data-chart-id="speed"]');
  return {
    samples: Number(await host.getAttribute('data-view-samples')),
    highest: Number(await host.getAttribute('data-view-max')),
  };
}

/** The hero number of a speed card, which stands first in its body. */
async function heroOf(card: Locator): Promise<number> {
  const text = (await card.locator('b').first().textContent()) ?? '';
  return Number(text.replace(/[^\d]/g, ''));
}

test.describe('A1 and A2: Activity reads the requests, at their depth', () => {
  test('the figures, the depth, the cache share, and one dot per request', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, AGENT, 'activity');

    const speed = card(page, 'activity-speed');
    // The hero is a generation speed: the requests answer at 145-238, so the token-weighted mean of
    // the range lies inside that band — the 109 of the wall clock, far under it, is what this replaces.
    expect(await heroOf(speed)).toBeGreaterThanOrEqual(150);
    expect(await heroOf(speed)).toBeLessThanOrEqual(235);
    // The depth the speed was measured at, beside it.
    await expect(speed.getByText('bei ~294K Kontext')).toBeVisible();
    // The real prefill speed of the new part: ~5,600 tokens/s of reading.
    const prompt = speed.locator('p > span').filter({ hasText: /^Prompt/ }).first();
    expect(Number((await prompt.innerText()).replace(/[^\d]/g, ''))).toBeGreaterThan(3000);
    // The two lines that make that figure readable on a machine that reads little anew.
    await expect(speed.getByText(/^Meist [\d.,]+ neue Tokens je Anfrage \(Median\)$/)).toBeVisible();
    await expect(speed.getByText('Aus dem Cache 99,9 %')).toBeVisible();
    // The chart names its dots, and draws exactly the requests of the range.
    await expect(speed.getByText('Ein Punkt je Anfrage')).toBeVisible();
    // The hour is as long as the list the daemon keeps, so its count is a floor and the chart draws
    // exactly that many dots: one per request, not one per 5-second sample of the ring.
    const hour = await figureNumber(speed, /^Anfragen/);
    expect(hour).toBeGreaterThanOrEqual(200);
    // The window moves with the clock, so the oldest dots may have left it since the count was read.
    expect(Math.abs((await drawn(page)).samples - hour), 'one dot per request over the hour').toBeLessThanOrEqual(3);

    await chooseRange(page, 'm5');
    const five = await figureNumber(speed, /^Anfragen/);
    expect(five).toBeLessThan(hour);
    expect(Math.abs((await drawn(page)).samples - five), 'one dot per request in five minutes').toBeLessThanOrEqual(3);

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await shot(page, 'activity-speed-de');
  });

  test('the count of a range that reaches the end of the kept list is said as a floor', async ({ page }) => {
    await open(page, AGENT, 'activity');
    const speed = card(page, 'activity-speed');
    // The count carries a `+`: the hour is as long as the list the daemon keeps.
    const count = speed.locator('p > span').filter({ hasText: /^Anfragen/ }).first();
    await expect(count).toContainText('+');
    await expect(count).toContainText(/\d/);
    await expect(speed.getByText('Nur die letzten Anfragen sind gespeichert')).toBeVisible();
  });
});

/** The chart's table, opened: every cell of its first value column (the dots), as numbers (`null` for a gap). */
async function chartColumn(card: Locator): Promise<readonly (number | null)[]> {
  await card.getByRole('button', { name: 'Als Tabelle' }).click();
  const cells = await card.locator('table tbody tr td:nth-of-type(1)').allInnerTexts();
  await card.getByRole('button', { name: 'Als Diagramm' }).click();
  return cells.map((cell) => {
    const bare = cell.trim();
    if (bare === '') return null; // a moment with no request of its own
    const digits = Number(bare.replace(/[^\d.,-]/g, '').replace(',', '.'));
    return Number.isFinite(digits) ? digits : null;
  });
}

test.describe('A3: Home reads the same requests', () => {
  test('the strip and the speed card answer in German, at the same depth', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, AGENT, 'home');

    const tps = page.locator('[data-strip-figure="tps"]');
    expect(await heroOf(tps)).toBeGreaterThanOrEqual(150);
    expect(await heroOf(tps)).toBeLessThanOrEqual(235);
    // The tooltip says what the number is: the per-request figure, and the depth it was measured at.
    await expect(tps).toHaveAttribute('title', /bei ~294K Kontext/);
    await expect(tps).toHaveAttribute('title', /eigenen Geschwindigkeit je Anfrage/);

    const speed = card(page, 'home-speed');
    expect(await heroOf(speed)).toBeGreaterThanOrEqual(150);
    await expect(speed.getByText('bei ~294K Kontext')).toBeVisible();
    await expect(speed.getByText(/^Meist [\d.,]+ neue Tokens je Anfrage \(Median\)$/)).toBeVisible();
    await expect(speed.getByText('Aus dem Cache 99,9 %')).toBeVisible();
    const prompt = speed.locator('p > span').filter({ hasText: /^Prompt \(neue Tokens\)/ }).first();
    expect(Number((await prompt.innerText()).replace(/[^\d]/g, ''))).toBeGreaterThan(3000);

    // The chart below tells the same story as the hero: one value per request, at the time the
    // request ended — not the 5-second throughput of the ring.
    await expect(speed.getByRole('img', { name: /· Ein Punkt je Anfrage$/ })).toBeVisible();
    const peak = await figureNumber(speed, /^Spitze/);
    const values = await chartColumn(speed);
    const filled = values.filter((value): value is number => value !== null);
    expect(filled.length, 'the requests of the range are in the line').toBeGreaterThan(0);
    expect(Math.max(...filled), 'the line holds the peak the card states').toBeCloseTo(peak, 1);
    expect(Math.min(...filled), 'no point of it is a throughput sample of this fixture').toBeGreaterThanOrEqual(145);

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(seen.problems).toEqual([]);
    await shot(page, 'home-de');
  });
});

test.describe('A4: an engine that reports no per-request figure', () => {
  test('the start page keeps the 5-second samples in its chart and names them', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'scenario=ready&requests=off', 'home');
    const speed = card(page, 'home-speed');
    // No request figures: the samples stand in, and the line says so in its read-out and in its table.
    await expect(speed.getByRole('img', { name: /· Durchsatz \(5-Sekunden-Mittel\)$/ })).toBeVisible();
    await speed.getByRole('button', { name: 'Als Tabelle' }).click();
    await expect(speed.getByRole('columnheader', { name: 'Durchsatz (5-Sekunden-Mittel)' })).toBeVisible();
    await speed.getByRole('button', { name: 'Als Diagramm' }).click();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(seen.problems).toEqual([]);
  });

  test('keeps the 5-second samples and calls the figure a throughput', async ({ page }) => {
    await open(page, 'scenario=ready&requests=off', 'activity');
    await chooseRange(page, 'm5');
    const speed = card(page, 'activity-speed');
    // No request figures: the samples stand in, and the card names them for what they are.
    await expect(speed.getByText('Durchsatz (5-Sekunden-Mittel)')).toBeVisible();
    await expect(speed.getByText(/^Meist [\d.,]+ neue Tokens je Anfrage \(Median\)$/)).toHaveCount(0);
    expect((await drawn(page)).samples).toBeGreaterThan(40);
    await shot(page, 'activity-samples-de');
  });
});

test.describe('A5: the same page in English', () => {
  test('the words, and nothing that sticks out', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, AGENT, 'activity', 'en');
    const speed = card(page, 'activity-speed');
    await expect(speed.getByText('at ~294K context')).toBeVisible();
    await expect(speed.getByText(/^Typically [\d.,]+ new tokens per request \(median\)$/)).toBeVisible();
    await expect(speed.getByText('From cache 99.9 %')).toBeVisible();
    await expect(speed.getByText('One point per request')).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    await shot(page, 'activity-speed-en');
  });
});
