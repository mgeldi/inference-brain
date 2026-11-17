import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Energy page against the fixture build: the cost of any period, by day, with the CPU, the GPU and
// both; the period picker (Day, Week, Month, Year, two dates); the split by model; the average cost
// per model; and the states of a PC that reports less. The fixture's ledger reaches 45 days back, so
// the month before this one has data whatever day it is run on. Structure is asserted; the pictures go
// to target/desktop-shots/energy/.

type Theme = (typeof THEMES)[number];
type Lang = (typeof LANGS)[number];

/** Opens the Energy page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark', lang: Lang = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}&lang=${lang}#/energy`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(summary(page)).toBeVisible();
}

const summary = (page: Page): Locator => page.locator('section[aria-labelledby="energy-summary"]');
const chart = (page: Page): Locator => page.locator('section[aria-labelledby="energy-chart"]');
const byModel = (page: Page): Locator => page.locator('section[aria-labelledby="energy-by-model"]');
const rates = (page: Page): Locator => page.locator('section[aria-labelledby="energy-rates"]');
const figure = (page: Page, part: 'total' | 'cpu' | 'gpu'): Locator => summary(page).locator(`[data-figure="${part}"]`);
const kind = (page: Page, name: string | RegExp): Locator => page.getByRole('radio', { name, exact: typeof name === 'string' });
const previous = (page: Page): Locator => page.locator('[data-step="previous"]');
const next = (page: Page): Locator => page.locator('[data-step="next"]');
const fromField = (page: Page): Locator => page.locator('input[type="date"]').nth(0);
const toField = (page: Page): Locator => page.locator('input[type="date"]').nth(1);
const label = (page: Page): Locator => page.locator('[data-period]');

/** The number a cost or energy text holds: `€12.40`, `12,40 €`, `0.118 kWh` are 12.4, 12.4, 0.118. */
function numberOf(text: string): number {
  const digits = text.replace(/[^\d.,]/g, '');
  const comma = digits.lastIndexOf(',');
  const point = digits.lastIndexOf('.');
  const decimal = Math.max(comma, point);
  if (decimal < 0) return Number(digits);
  return Number(`${digits.slice(0, decimal).replace(/[.,]/g, '')}.${digits.slice(decimal + 1)}`);
}

/** Opens the page with the clock of the page fixed at `at`, so that a month and a price change have a known shape. */
async function openAt(page: Page, query: string, at: Date, lang: Lang = 'en'): Promise<void> {
  await page.clock.setFixedTime(at);
  await open(page, query, 'dark', lang);
}

/** The daemon stops answering reads of the ledger (a restart, a timeout); `mend` lets it answer again. */
async function breakReads(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { energy: { history: (query: unknown) => Promise<unknown> } };
    Reflect.set(window, 'goodRead', api.energy.history);
    api.energy.history = () => Promise.reject(new Error('the daemon did not answer'));
  });
}

async function mend(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { energy: { history: (query: unknown) => Promise<unknown> } };
    api.energy.history = Reflect.get(window, 'goodRead') as typeof api.energy.history;
  });
}

const FAILED = 'The energy figures could not be read. Details are in the logs.';
const NOT_KEPT = 'This background service keeps no energy history yet.';

/** What the page has that sticks out of the card it is in: the names of the elements. */
function stuckOut(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const found: string[] = [];
    for (const section of document.querySelectorAll('main section')) {
      const edge = section.getBoundingClientRect().right;
      for (const child of section.querySelectorAll('*')) {
        const box = child.getBoundingClientRect();
        if (box.width > 0 && box.right > edge + 1) found.push(`${child.tagName} ${child.textContent.slice(0, 24)}`);
      }
    }
    return found;
  });
}

/** The two dates a person might pick: the first of last month and the last of it, as `yyyy-mm-dd`. */
function lastMonth(): { from: string; to: string } {
  const now = new Date();
  const two = (n: number): string => String(n).padStart(2, '0');
  const value = (date: Date): string => `${String(date.getFullYear())}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
  return { from: value(new Date(now.getFullYear(), now.getMonth() - 1, 1)), to: value(new Date(now.getFullYear(), now.getMonth(), 0)) };
}

test.describe('the page opens on this month, cost first', () => {
  test('has the head, the summary of the three parts, the chart by day, and who had the machine', async ({ page }) => {
    await open(page, 'scenario=ready');

    await expect(page.getByRole('heading', { level: 1, name: 'Energy' })).toBeVisible();
    await expect(page.getByText('What the CPU and the GPU used and what it cost')).toBeVisible();
    await expect(kind(page, 'Month')).toBeChecked();
    for (const name of ['Day', 'Week', 'Month', 'Year', 'Custom']) await expect(kind(page, name)).toBeVisible();
    await expect(label(page)).toHaveText(new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric' }).format(new Date()));
    await expect(next(page)).toBeDisabled();
    await expect(page.getByRole('button', { name: 'This month' })).toBeDisabled();

    for (const part of ['total', 'cpu', 'gpu'] as const) {
      await expect(figure(page, part).locator('[data-cost]')).toContainText(/^€\d/);
      await expect(figure(page, part).locator('[data-kwh]')).toContainText(/kWh$/);
    }
    await expect(summary(page).getByText('Estimate', { exact: true })).toBeVisible();
    await expect(chart(page).getByRole('heading', { name: 'By day' })).toBeVisible();
    await expect(chart(page).getByRole('radio', { name: 'Total' })).toBeChecked();
    await expect(chart(page).getByRole('radio', { name: 'Cost' })).toBeChecked();
    await expect(chart(page).getByText('Cost, CPU and GPU together')).toBeVisible();
    await expect(byModel(page).getByRole('heading', { name: 'By model' })).toBeVisible();
    await expect(rates(page).getByRole('heading', { name: 'Average per model' })).toBeVisible();
  });

  test('the cost of the total is the daemon\'s, above its energy, and the parts are what it says for the CPU and the GPU', async ({ page }) => {
    await open(page, 'scenario=ready');
    await previous(page).click();
    await expect(label(page)).not.toHaveText(new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric' }).format(new Date()));
    await expect(figure(page, 'total').locator('[data-cost]')).toBeVisible();

    const cost = async (part: 'total' | 'cpu' | 'gpu'): Promise<number> => numberOf(await figure(page, part).locator('[data-cost]').innerText());
    const [total, cpu, gpu] = [await cost('total'), await cost('cpu'), await cost('gpu')];
    expect(total).toBeGreaterThan(0);
    expect(cpu + gpu).toBeCloseTo(total, 1);
    expect(gpu).toBeGreaterThan(cpu);
  });
});

test.describe('the period picker', () => {
  test('Day, Week, Month and Year each show their own period, bucketed by hour, day, day and month', async ({ page }) => {
    await open(page, 'scenario=ready');

    await kind(page, 'Day').click();
    await expect(chart(page).getByRole('heading', { name: 'By hour' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Today' })).toBeDisabled();
    await kind(page, 'Week').click();
    await expect(label(page)).toContainText(/^Week \d+ · /);
    await expect(chart(page).getByRole('heading', { name: 'By day' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'This week' })).toBeDisabled();
    await kind(page, 'Year').click();
    await expect(label(page)).toHaveText(String(new Date().getFullYear()));
    await expect(chart(page).getByRole('heading', { name: 'By month' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'This year' })).toBeDisabled();
    await kind(page, 'Month').click();
    await expect(chart(page).getByRole('heading', { name: 'By day' })).toBeVisible();
  });

  test('moves the last date a custom range may name at midnight, by itself: a period that is over is not read again, so only the clock renders the page then (`clock.ts`)', async ({ page }) => {
    // Ten minutes before midnight, on a clock the test runs.
    await page.clock.install({ time: new Date(2026, 10, 17, 23, 50) });
    await open(page, 'scenario=ready');
    await kind(page, 'Custom').click();
    await fromField(page).fill('2026-11-01');
    await toField(page).fill('2026-11-10');
    await expect(toField(page)).toHaveAttribute('max', '2026-11-17');

    await page.clock.runFor(20 * 60_000);

    await expect(toField(page)).toHaveAttribute('max', '2026-11-18');
    await expect(fromField(page)).toHaveAttribute('max', '2026-11-18');
  });

  test('‹ and › step by the kind and "This month" comes back; › stops at the present', async ({ page }) => {
    await open(page, 'scenario=ready');
    const thisMonth = await label(page).innerText();

    await previous(page).click();
    const before = await label(page).innerText();
    expect(before).not.toBe(thisMonth);
    await expect(page.getByRole('button', { name: 'This month' })).toBeEnabled();
    await expect(next(page)).toBeEnabled();
    await expect(chart(page).locator('[data-bar]').first()).toBeVisible();
    await previous(page).click();
    await expect(label(page)).not.toHaveText(before);
    await next(page).click();
    await expect(label(page)).toHaveText(before);
    await next(page).click();
    await expect(label(page)).toHaveText(thisMonth);
    await expect(next(page)).toBeDisabled();

    await previous(page).click();
    await page.getByRole('button', { name: 'This month' }).click();
    await expect(label(page)).toHaveText(thisMonth);
  });

  test('a period before the ledger began has nothing measured, and says so, with no zero', async ({ page }) => {
    await open(page, 'scenario=ready');
    await kind(page, 'Year').click();
    await previous(page).click();
    await previous(page).click();

    await expect(summary(page)).toContainText('Nothing was measured in this period.');
    for (const part of ['total', 'cpu', 'gpu'] as const) await expect(figure(page, part)).toContainText('–');
    await expect(figure(page, 'total').locator('[data-cost]')).toHaveCount(0);
    await expect(chart(page)).toContainText('Nothing was measured in this period');
    await expect(chart(page).locator('[data-bar]')).toHaveCount(0);
  });

  test('a custom range takes two dates, reads them by the day, and refuses a reversed one while the old data stays', async ({ page }) => {
    await open(page, 'scenario=ready');
    await kind(page, 'Custom').click();
    const { from, to } = lastMonth();
    await fromField(page).fill(from);
    await toField(page).fill(to);

    await expect(chart(page).getByRole('heading', { name: 'By day' })).toBeVisible();
    await expect(chart(page).locator('[data-bar]').first()).toBeVisible();
    const total = await figure(page, 'total').locator('[data-cost]').innerText();
    expect(numberOf(total)).toBeGreaterThan(0);

    await toField(page).fill('2020-01-01');
    await expect(page.getByRole('alert').filter({ hasText: 'Enter a start date on or before the end date.' })).toBeVisible();
    await expect(fromField(page)).toHaveAttribute('aria-invalid', 'true');
    await expect(figure(page, 'total').locator('[data-cost]')).toHaveText(total);
    await expect(next(page)).toHaveCount(0);

    // one day is read by the hour, a long range by the month
    await fromField(page).fill(from);
    await toField(page).fill(from);
    await expect(chart(page).getByRole('heading', { name: 'By hour' })).toBeVisible();
    await fromField(page).fill('2025-01-01');
    await toField(page).fill(to);
    await expect(chart(page).getByRole('heading', { name: 'By month' })).toBeVisible();
  });
});

test.describe('the price a period was made at', () => {
  const NOVEMBER_18 = new Date(2026, 10, 18, 12, 0);

  test('a month in the past shows the price of that time, from the daemon\'s timeline, and not the price in force now', async ({ page }) => {
    await openAt(page, 'scenario=ready', NOVEMBER_18);
    await previous(page).click();

    await expect(label(page)).toHaveText('October 2026');
    await expect(summary(page).locator('[data-period-price]')).toHaveText('€0.30 per kWh');
    await expect(summary(page).locator('[data-price]')).not.toContainText('0.32');
  });

  test('a month that holds a change of the price shows both, each with its date', async ({ page }) => {
    await openAt(page, 'scenario=ready', NOVEMBER_18);

    await expect(label(page)).toHaveText('November 2026');
    await expect(summary(page).locator('[data-period-price]')).toHaveText('€0.30 per kWh, from Nov 6, 2026: €0.32');
  });

  test('in German, with the German dates and comma', async ({ page }) => {
    await openAt(page, 'scenario=ready', NOVEMBER_18, 'de');

    await expect(summary(page).locator('[data-period-price]')).toHaveText(/^0,30\s€ je kWh, ab 6\. Nov\. 2026: 0,32\s€$/);
  });

  test('a period without a price says "–" and offers to set one', async ({ page }) => {
    await openAt(page, 'scenario=ready&price=none', NOVEMBER_18);

    await expect(summary(page).locator('[data-period-price]')).toHaveText('–');
    await expect(summary(page).getByRole('button', { name: 'Set price' })).toBeVisible();
  });
});

test.describe('the custom range has bounds, and says what is wrong', () => {
  test('a year being typed passes through years before 2000 with the right reason, and the old data stays', async ({ page }) => {
    await open(page, 'scenario=ready');
    await kind(page, 'Custom').click();
    const total = await figure(page, 'total').locator('[data-cost]').innerText();
    const alert = page.getByRole('alert').filter({ hasText: /\S/ });

    for (const year of ['0002', '0020', '0202', '1835']) {
      await fromField(page).fill(`${year}-11-01`);
      await expect(alert, year).toHaveText('Enter a date in 2000 or later.');
      await expect(figure(page, 'total').locator('[data-cost]'), year).toHaveText(total);
    }
    await expect(page.locator('[data-failed]')).toHaveCount(0);
    await expect(page.locator('[data-unavailable]')).toHaveCount(0);
  });

  test('more than ten years is refused in words, and so is a date that is none or a reversed range', async ({ page }) => {
    await open(page, 'scenario=ready');
    await kind(page, 'Custom').click();
    const alert = page.getByRole('alert').filter({ hasText: /\S/ });

    await fromField(page).fill('2000-01-01');
    await expect(alert).toHaveText('Choose a period of 10 years or less.');
    await fromField(page).fill('');
    await expect(alert).toHaveText('Enter a valid date.');
    await fromField(page).fill('2026-01-01');
    await toField(page).fill('2025-01-01');
    await expect(alert).toHaveText('Enter a start date on or before the end date.');
    await fromField(page).fill('2016-11-02');
    await toField(page).fill('2026-11-01');
    await expect(alert).toHaveCount(0);
    await expect(chart(page).getByRole('heading', { name: 'By month' })).toBeVisible();
  });

  test('the fields offer no day before 2000 and none after today', async ({ page }) => {
    await open(page, 'scenario=ready');
    await kind(page, 'Custom').click();

    for (const field of [fromField(page), toField(page)]) {
      await expect(field).toHaveAttribute('min', '2000-01-01');
      await expect(field).toHaveAttribute('max', /^\d{4}-\d{2}-\d{2}$/);
    }
  });

  test('says each reason in German', async ({ page }) => {
    await open(page, 'scenario=ready', 'dark', 'de');
    await kind(page, 'Von – bis').click();
    const alert = page.getByRole('alert').filter({ hasText: /\S/ });

    await fromField(page).fill('1999-01-01');
    await expect(alert).toHaveText('Ein Datum ab dem Jahr 2000 eingeben.');
    await fromField(page).fill('2000-01-01');
    await expect(alert).toHaveText('Einen Zeitraum von höchstens 10 Jahren wählen.');
    await fromField(page).fill('');
    await expect(alert).toHaveText('Ein gültiges Datum eingeben.');
  });
});

test.describe('the chart', () => {
  // From this day the first of last month is 35 days back, inside the 45 days the ledger reaches, so its hours are
  // all recorded. On the real clock they are only until the middle of the month, and from then in part or not at all.
  const NOVEMBER_5 = new Date(2026, 10, 5, 12, 0);

  test('switches the part and the unit: the legend says which, and the unit switch leaves the cost for the energy', async ({ page }) => {
    await open(page, 'scenario=ready');
    await previous(page).click();

    await chart(page).getByRole('radio', { name: 'CPU' }).click();
    await expect(chart(page).getByText('Cost, CPU', { exact: true })).toBeVisible();
    await chart(page).getByRole('radio', { name: 'GPU' }).click();
    await expect(chart(page).getByText('Cost, GPU', { exact: true })).toBeVisible();
    await chart(page).getByRole('radio', { name: 'Energy' }).click();
    await expect(chart(page).getByText('Energy, GPU', { exact: true })).toBeVisible();
    await chart(page).getByRole('radio', { name: 'Total' }).click();
    await expect(chart(page).getByText('Energy, CPU and GPU together')).toBeVisible();
  });

  test('is an image with a summary that names the total and the highest bucket, in the part and the unit', async ({ page }) => {
    await open(page, 'scenario=ready');
    await previous(page).click();

    const svg = chart(page).locator('svg[role="img"]');
    await expect(svg).toHaveAttribute('aria-label', /^Cost, CPU and GPU together, .+: total €[\d.]+, highest €[\d.]+ \(.+\)$/);
  });

  test('has a table of the same numbers, with a word for a day nothing was measured', async ({ page }) => {
    await openAt(page, 'scenario=ready&energy=gaps', NOVEMBER_5);
    await previous(page).click();
    await kind(page, 'Day').click();
    await chart(page).getByRole('button', { name: 'Show as table' }).click();

    const table = chart(page).getByRole('table');
    await expect(table).toBeVisible();
    await expect(table.getByRole('columnheader', { name: 'Time' })).toBeVisible();
    // the hours the background service did not run
    await expect(table.getByRole('cell', { name: 'not measured' }).first()).toBeVisible();
    await expect(table.getByRole('cell', { name: /^€\d/ }).first()).toBeVisible();
    await chart(page).getByRole('button', { name: 'Show as chart' }).click();
    await expect(chart(page).locator('svg[role="img"]')).toBeVisible();
  });

  test('has a bar for a measured hour and none for an hour nothing was measured in', async ({ page }) => {
    await openAt(page, 'scenario=ready&energy=gaps', NOVEMBER_5);
    await previous(page).click();
    await kind(page, 'Day').click();

    // Oct 1: 24 hours, and the service did not run in three of them
    await expect(chart(page).locator('[data-bar]')).toHaveCount(21);
  });

  test('draws a hover tooltip with the value and the time', async ({ page }) => {
    await open(page, 'scenario=ready');
    await previous(page).click();
    const plot = chart(page).locator('svg[role="img"] rect[fill="transparent"]');
    const box = await plot.boundingBox();
    if (box === null) throw new Error('no plot');
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);

    await expect(chart(page).locator('.shadow-pop')).toContainText(/€\d/);
  });
});

test.describe('who had the machine, and what a model costs on average', () => {
  test('splits the period by model, no model and the lent GPU, with a share each, and says it is an estimate', async ({ page }) => {
    await open(page, 'scenario=ready');
    await previous(page).click();

    await expect(byModel(page).getByText('Estimate', { exact: true })).toBeVisible();
    await expect(byModel(page).locator('[data-owner="model"]')).toContainText('Swift 1.5 IQ3_S');
    await expect(byModel(page).locator('[data-owner="model"]')).toContainText(/ loaded/);
    await expect(byModel(page).locator('[data-owner="none"]')).toContainText('No model loaded');
    await expect(byModel(page).locator('[data-owner="model"] [data-value]')).toContainText(/^€\d/);
    await expect(byModel(page)).toContainText(/\d+\s?%/);
    await expect(byModel(page)).toContainText('While a model was loaded, idle time included.');
  });

  test('lists the models that have answered while measured, cheapest first, with their qualifiers, and each opens its page', async ({ page }) => {
    await open(page, 'scenario=ready');
    const rows = rates(page).locator('[data-rate-of]');

    await expect(rows).toHaveCount(3);
    await expect(rows.nth(0)).toContainText('Borealis 27B');
    await expect(rows.nth(0)).toContainText('GPU only · 62% measured · approximate');
    await expect(rows.nth(1)).toContainText('Aster 35B-A3B');
    await expect(rows.nth(2)).toContainText('few answers so far');
    await expect(rows.nth(0).locator('[data-value]')).toHaveText('€0.30');
    await expect(rates(page)).toContainText('per 1M answer tokens');
    await expect(rates(page)).toContainText('Only the time spent answering counts, at the current price.');

    await rows.nth(1).getByRole('link', { name: 'Aster 35B-A3B' }).click();
    expect(await page.evaluate(() => window.location.hash)).toBe('#/models/aster-35b-a3b');
  });
});

test.describe('without a price', () => {
  test('shows the energy only: no estimate, no unit switch, a sentence and a button to set one', async ({ page }) => {
    await open(page, 'scenario=ready&price=none');

    await expect(figure(page, 'total').locator('[data-cost]')).toHaveCount(0);
    await expect(figure(page, 'total').locator('[data-kwh]')).toContainText(/kWh$/);
    await expect(summary(page).getByText('Estimate', { exact: true })).toHaveCount(0);
    await expect(summary(page).getByText('Set an electricity price to see the cost.')).toBeVisible();
    await expect(summary(page).getByRole('button', { name: 'Set price' })).toBeVisible();
    await expect(chart(page).getByRole('radio', { name: 'Cost' })).toHaveCount(0);
    await expect(chart(page).getByText('Energy, CPU and GPU together')).toBeVisible();
    // the split by model and the averages are attributions, so they are estimates in kWh as well
    await expect(byModel(page).getByText('Estimate', { exact: true })).toBeVisible();
    await expect(rates(page).getByText('Estimate', { exact: true })).toBeVisible();
    await expect(rates(page).locator('[data-rate-of]').first().locator('[data-value]')).toContainText(/kWh$/);
  });

  test('a first price applies to the whole history and brings the costs: the figures move', async ({ page }) => {
    await open(page, 'scenario=ready&price=none');
    await previous(page).click();
    await summary(page).getByRole('button', { name: 'Set price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await expect(dialog.getByText('The first price also applies to everything measured so far.')).toBeVisible();
    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,5');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);

    const cost = numberOf(await figure(page, 'total').locator('[data-cost]').innerText());
    const kwh = numberOf(await figure(page, 'total').locator('[data-kwh]').innerText());
    expect(cost).toBeCloseTo(kwh * 0.5, 0);
    await expect(chart(page).getByRole('radio', { name: 'Cost' })).toBeChecked();
  });
});

test.describe('a price change through the dialog', () => {
  test('moves the figures: a higher price from now on costs more over this month, and a price for the whole history prices all of it', async ({ page }) => {
    await open(page, 'scenario=ready');
    await previous(page).click();
    const before = numberOf(await figure(page, 'total').locator('[data-cost]').innerText());
    await expect(summary(page).locator('[data-price]')).toContainText(/€0\.(30|32) per kWh/);

    await summary(page).getByRole('button', { name: 'Change' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await dialog.getByRole('radio', { name: 'For the whole history' }).click();
    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,64');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);

    await expect(summary(page).locator('[data-price]')).toContainText('€0.64 per kWh');
    await expect.poll(async () => numberOf(await figure(page, 'total').locator('[data-cost]').innerText())).toBeGreaterThan(before * 1.9);
  });

  test('removing the price takes the costs away and keeps the energy', async ({ page }) => {
    await open(page, 'scenario=ready');
    await summary(page).getByRole('button', { name: 'Change' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await dialog.getByRole('button', { name: 'Remove price' }).click();
    await dialog.getByRole('button', { name: 'Remove all prices' }).click();
    await expect(dialog).toHaveCount(0);

    await expect(figure(page, 'total').locator('[data-cost]')).toHaveCount(0);
    await expect(figure(page, 'total').locator('[data-kwh]')).toContainText(/kWh$/);
    await expect(summary(page).getByRole('button', { name: 'Set price' })).toBeVisible();
  });
});

test.describe('a PC and a daemon that report less', () => {
  test('a month the service did not always run says how much was measured, and while the service did not run nothing is measured', async ({ page }) => {
    await open(page, 'scenario=ready&energy=gaps');
    await previous(page).click();

    await expect(summary(page).locator('[data-coverage]')).toContainText(/^Measured .+ of .+\. While the background service does not run, nothing is measured\.$/);
  });

  test('a PC that does not report the CPU says "not reported", not "not measured", gives the reason in words and calls the total the GPU', async ({ page }) => {
    await open(page, 'scenario=ready&energy=nocpu');

    await expect(figure(page, 'cpu')).toContainText('Not reported on this PC');
    await expect(figure(page, 'cpu')).not.toContainText('not measured');
    await expect(figure(page, 'cpu').locator('[data-cost]')).toHaveCount(0);
    await expect(summary(page).locator('[data-note]')).toHaveText("This PC does not report the CPU's power, so the total is the GPU alone.");
    await expect(figure(page, 'total').locator('[data-cost]')).toBeVisible();
    await expect(chart(page).getByText('Cost, GPU', { exact: true })).toBeVisible();
    await expect(chart(page).getByText('Cost, CPU and GPU together')).toHaveCount(0);
    await expect(chart(page).locator('svg[role="img"]')).toHaveAttribute('aria-label', /^Cost, GPU, /);
    await expect(chart(page).getByRole('radio', { name: 'CPU' })).toBeDisabled();
    await expect(chart(page).getByRole('radio', { name: 'GPU' })).toBeEnabled();
    // a reader of the screen is told the reason too, as the segment's description
    const cpu = chart(page).getByRole('radio', { name: 'CPU' });
    await expect(cpu).toHaveAccessibleDescription('Not reported on this PC');
  });

  test('a PC that reports neither says so and shows no "nothing was measured"', async ({ page }) => {
    await open(page, 'scenario=ready&energy=none');

    await expect(summary(page).locator('[data-note]')).toHaveText('This PC reports no power for the CPU or the GPU.');
    for (const part of ['total', 'cpu', 'gpu'] as const) await expect(figure(page, part)).toContainText('Not reported on this PC');
    await expect(summary(page)).not.toContainText('Nothing was measured in this period.');
  });

  test('a GPU known from power readings says so under the chart', async ({ page }) => {
    await open(page, 'scenario=ready&energy=power');
    await expect(chart(page)).toContainText('GPU energy is worked out from power readings.');
  });

  test('a ledger another daemon holds says the history cannot be saved, and still shows today', async ({ page }) => {
    await open(page, 'scenario=ready&energy=locked');

    await expect(page.locator('[data-persistence]')).toHaveText('The history cannot be saved. Details are in the logs.');
    await expect(figure(page, 'total').locator('[data-cost]')).toBeVisible();
  });

  test('a daemon older than the ledger says so plainly: no period to pick, no price to set, no skeleton that never ends', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=ready&energy=off&theme=dark&lang=en#/energy');
    await ready(page);

    await expect(page.locator('[data-unavailable]')).toHaveText(NOT_KEPT);
    await expect(page.getByRole('heading', { level: 1, name: 'Energy' })).toBeVisible();
    await expect(page.getByRole('radio')).toHaveCount(0);
    await expect(page.getByRole('button', { name: /price/i })).toHaveCount(0);
    await expect(page.locator('[data-cost]')).toHaveCount(0);
    await expect(summary(page)).toHaveCount(0);
    await expect(page.locator('.animate-pulse')).toHaveCount(0);
    await expect(page.locator('[data-failed]')).toHaveCount(0);
  });

  test('a read that fails is an error with a way to try again, never "keeps no energy history"', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=ready&energy=failing&theme=dark&lang=en#/energy');
    await ready(page);

    await expect(page.locator('[data-failed]')).toContainText(FAILED);
    await expect(page.locator('[data-failed]').getByRole('button', { name: 'Try again' })).toBeVisible();
    await expect(page.locator('[data-unavailable]')).toHaveCount(0);
    await expect(page.getByText(NOT_KEPT)).toHaveCount(0);
    await expect(kind(page, 'Month')).toBeChecked();
  });

  test('a good read clears the error: Try again asks at once, and a period in the past is asked again', async ({ page }) => {
    await open(page, 'scenario=ready');
    await breakReads(page);
    await previous(page).click();
    await expect(page.locator('[data-failed]')).toContainText(FAILED);
    await expect(summary(page)).toHaveCount(0);

    await mend(page);
    await page.locator('[data-failed]').getByRole('button', { name: 'Try again' }).click();
    await expect(page.locator('[data-failed]')).toHaveCount(0);
    await expect(figure(page, 'total').locator('[data-cost]')).toBeVisible();
  });

  test('a period in the past that failed is asked again by itself, and the failure of one period is not shown for the next', async ({ page }) => {
    await page.clock.install();
    await open(page, 'scenario=ready');
    await breakReads(page);
    await previous(page).click();
    await expect(page.locator('[data-failed]')).toBeVisible();

    await mend(page);
    await page.clock.runFor(61_000);
    await expect(page.locator('[data-failed]')).toHaveCount(0);
    await expect(figure(page, 'total').locator('[data-cost]')).toBeVisible();

    await breakReads(page);
    await previous(page).click();
    await expect(page.locator('[data-failed]')).toBeVisible();
    await mend(page);
    await next(page).click();
    // the period that was answered before is shown at once, not the failure of the one in between
    await expect(page.locator('[data-failed]')).toHaveCount(0);
    await expect(figure(page, 'total').locator('[data-cost]')).toBeVisible();
  });

  test('a read that fails after an answer keeps the answer on screen', async ({ page }) => {
    await page.clock.install();
    await open(page, 'scenario=ready');
    const total = await figure(page, 'total').locator('[data-cost]').innerText();
    await breakReads(page);
    await page.clock.runFor(61_000);

    await expect(page.locator('[data-failed]')).toHaveCount(0);
    await expect(figure(page, 'total').locator('[data-cost]')).toHaveText(total);
  });

  test('a daemon that is gone has the Start page\'s own words, and the page waits for its first answer', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=daemon-gone&theme=dark&lang=en#/energy');
    await ready(page);

    await expect(page.getByRole('heading', { level: 1, name: 'Energy' })).toBeVisible();
    await expect(page.locator('[data-cost]')).toHaveCount(0);
  });
});

test.describe('the sidebar and the palette', () => {
  test('lists Energy after Activity, and the palette finds it', async ({ page }) => {
    await open(page, 'scenario=ready');
    const nav = page.getByRole('complementary').getByRole('navigation', { name: 'Sections' });

    await expect(nav.getByRole('link', { name: 'Energy' })).toHaveAttribute('aria-current', 'page');
    const links = nav.getByRole('link');
    await expect(links.nth(5)).toHaveAccessibleName('Energy');
    await page.keyboard.press('Control+k');
    const palette = page.getByRole('dialog', { name: 'Search models, pages and actions' });
    await palette.getByRole('combobox').fill('energy');
    await expect(palette.getByRole('option', { name: /Energy/ }).first()).toBeVisible();
  });
});

test.describe('the page in every language and theme', () => {
  for (const theme of THEMES) {
    for (const lang of LANGS) {
      test(`${theme} and ${lang}: no overflow, no serious violation, clean, wide and small`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await open(page, 'scenario=ready', theme, lang);
        await previous(page).click();
        await expect(chart(page).locator('[data-bar]').first()).toBeVisible();

        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        expect(await stuckOut(page)).toEqual([]);
        await settled(page);
        await page.screenshot({ path: shotPath('energy', 'energy', `month-${theme}-${lang}`) });

        await page.setViewportSize({ width: 800, height: 520 });
        await settled(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await stuckOut(page)).toEqual([]);
        await page.screenshot({ path: shotPath('energy', 'energy', `month-${theme}-${lang}-small`) });
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }

  test('a custom range, the states of a PC that reports less, and the dialog are clean in both themes', async ({ page, baseURL }) => {
    // Ten page loads and twelve accessibility scans: one stalled load on a busy machine took the whole default.
    test.setTimeout(60_000);
    const seen = await watch(page, baseURL ?? '');
    for (const theme of THEMES) {
      for (const query of ['scenario=ready&energy=nocpu', 'scenario=ready&energy=gaps', 'scenario=ready&energy=locked', 'scenario=ready&price=none']) {
        await open(page, query, theme);
        expect(await overflow(page), query).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page), `${query} ${theme}`).toEqual([]);
        await settled(page);
        await page.screenshot({ path: shotPath('energy', 'energy', `${query.replace(/[=&]/g, '-')}-${theme}-en`) });
      }
      await open(page, 'scenario=ready', theme);
      await kind(page, 'Custom').click();
      const { from, to } = lastMonth();
      await fromField(page).fill(from);
      await toField(page).fill(to);
      await expect(chart(page).locator('[data-bar]').first()).toBeVisible();
      expect(await seriousViolations(page), `custom ${theme}`).toEqual([]);
      await page.screenshot({ path: shotPath('energy', 'energy', `custom-${theme}-en`) });
      await summary(page).getByRole('button', { name: 'Change' }).click();
      await expect(page.getByRole('dialog', { name: 'Electricity price' })).toBeVisible();
      await settled(page);
      expect(await seriousViolations(page), `dialog ${theme}`).toEqual([]);
      await page.screenshot({ path: shotPath('energy', 'energy', `dialog-${theme}-en`) });
    }
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('a dialog that is refused says it in the dialog', async ({ page }) => {
    await open(page, 'scenario=ready');
    await summary(page).getByRole('button', { name: 'Change' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await refuseNext(page, 'the file cannot be written', 'job');
    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,41');
    await dialog.getByRole('button', { name: 'Save' }).click();

    await expect(dialog.getByText('The price could not be saved. Details are in the logs.')).toBeVisible();
  });
});
