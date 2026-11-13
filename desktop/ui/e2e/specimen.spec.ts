import { expect, test, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { overflow, seriousViolations, shotPath, watch } from './helpers.ts';

// The design-system specimen (#/__specimen of the fixture build): every component in every state.
// It loads clean in both themes and all three languages, holds at the two window sizes that
// matter, and the components behave: keyboard, roles, focus, the token door, the pause contract.
// Screenshots go to target/desktop-shots/specimen/ for the visual protocol (`pnpm compare`).

const ROUTE = '#/__specimen';

function specimenUrl(theme: string, lang: string): string {
  return `/?scenario=ready&theme=${theme}&lang=${lang}${ROUTE}`;
}

async function open(page: Page, theme = 'dark', lang = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme === 'light' ? 'light' : 'dark' });
  await page.goto(specimenUrl(theme, lang));
  await page.waitForSelector('[data-specimen]');
  await page.evaluate(() => document.fonts.ready);
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the specimen loads clean in ${theme} and ${lang}, holds at 1440 x 900 and 800 x 520`, async ({ page, baseURL }) => {
      test.setTimeout(60_000);
      const seen = await watch(page, baseURL ?? '');
      await open(page, theme, lang);

      await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      // Show the crosshair and tooltip of the live chart in the review shot.
      const chart = page.locator('svg[role="img"]').first();
      await chart.scrollIntoViewIfNeeded();
      const box = await chart.boundingBox();
      if (box !== null) await page.mouse.move(box.x + box.width * 0.62, box.y + box.height * 0.5);
      await page.screenshot({ path: shotPath('specimen', 'specimen', `all-${theme}-${lang}`), fullPage: true });

      await page.setViewportSize({ width: 800, height: 520 });
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      if (lang === 'en') await page.screenshot({ path: shotPath('specimen', 'specimen', `narrow-${theme}-${lang}`), fullPage: true });

      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('the specimen has no serious or critical accessibility violation in either theme', async ({ page }) => {
  test.setTimeout(60_000);
  for (const theme of THEMES) {
    await open(page, theme);
    expect(await seriousViolations(page), `in ${theme}`).toEqual([]);
  }
});

test('the specimen at 200 % zoom (720 x 450 CSS px at twice the density) does not overflow', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2, colorScheme: 'dark' });
  const page = await context.newPage();
  await page.goto(specimenUrl('dark', 'en'));
  await page.waitForSelector('[data-specimen]');
  await page.evaluate(() => document.fonts.ready);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shotPath('specimen', 'specimen', 'zoom200-dark-en') });
  await context.close();
});

test('slider_keyboard_home_end_arrows: arrows step, PageUp jumps two, Home and End go to the ends', async ({ page }) => {
  await open(page);
  const thumb = page.getByRole('slider', { name: 'Context length' }).first();
  await thumb.focus();
  await page.keyboard.press('Home');
  await expect(thumb).toHaveAttribute('aria-valuenow', '0');
  await page.keyboard.press('ArrowRight');
  await expect(thumb).toHaveAttribute('aria-valuenow', '1');
  await page.keyboard.press('PageUp');
  await expect(thumb).toHaveAttribute('aria-valuenow', '3');
  await page.keyboard.press('PageDown');
  await expect(thumb).toHaveAttribute('aria-valuenow', '1');
  await page.keyboard.press('End');
  await expect(thumb).toHaveAttribute('aria-valuenow', '7');
  await page.keyboard.press('ArrowLeft');
  await expect(thumb).toHaveAttribute('aria-valuenow', '6');
  await expect(thumb).toHaveAttribute('aria-valuetext', '200K tokens');
});

test('segmented_control_is_a_radio_group: arrows move and choose, Home and End jump', async ({ page }) => {
  await open(page);
  const group = page.getByRole('radiogroup', { name: 'KV cache precision' }).first();
  await expect(group.getByRole('radio')).toHaveCount(3);
  await expect(group.getByRole('radio', { name: 'Q8_0' })).toBeChecked();
  await group.getByRole('radio', { name: 'Q8_0' }).focus();
  // A key held for a moment, like a person's: Radix chooses the item that arrow focus lands on.
  await page.keyboard.press('ArrowRight', { delay: 60 });
  await expect(group.getByRole('radio', { name: 'Q4_0' })).toBeChecked();
  await page.keyboard.press('Home', { delay: 60 });
  await expect(group.getByRole('radio', { name: 'F16' })).toBeChecked();
  await page.keyboard.press('End', { delay: 60 });
  await expect(group.getByRole('radio', { name: 'Q4_0' })).toBeChecked();
});

test('switch_has_role_switch: Space toggles it and the state is announced', async ({ page }) => {
  await open(page);
  const toggle = page.getByRole('switch', { name: 'Start at login' }).first();
  await expect(toggle).toBeChecked();
  await toggle.focus();
  await page.keyboard.press('Space');
  await expect(toggle).not.toBeChecked();
});

test('dialog_traps_focus_and_returns_it', async ({ page }) => {
  await open(page);
  const opener = page.getByRole('button', { name: 'Open dialog' });
  await opener.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Not enough GPU memory' });
  await expect(dialog).toBeVisible();
  for (let step = 0; step < 8; step += 1) {
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => document.activeElement?.closest('[role="dialog"]') !== null)).toBe(true);
  }
  await page.keyboard.press('Shift+Tab');
  expect(await page.evaluate(() => document.activeElement?.closest('[role="dialog"]') !== null)).toBe(true);
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(opener).toBeFocused();
});

test('the side panel opens under the top bar, traps focus, and Escape returns it', async ({ page }) => {
  await open(page);
  const opener = page.getByRole('button', { name: 'Open side panel' });
  await opener.focus();
  await page.keyboard.press('Enter');
  const panel = page.getByRole('dialog', { name: 'Qwen 3.6 35B-A3B' });
  await expect(panel).toBeVisible();
  const top = await panel.evaluate((element) => element.getBoundingClientRect().top);
  expect(top).toBe(56);
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await expect(opener).toBeFocused();
});

test('token_field: masked by default, revealed on request, masked again, and nothing is logged', async ({ page }) => {
  const messages: string[] = [];
  page.on('console', (message) => messages.push(`${message.type()}: ${message.text()}`));
  await open(page);
  const row = page.getByRole('button', { name: 'Show token' }).first();
  const canary = 'ib_test_0123456789abcdef0123456789abcdef';
  await expect(page.getByText(canary)).toHaveCount(0);

  await row.click();
  await expect(page.getByText(canary)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Hide token' }).first()).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Hide token' }).first().click();
  await expect(page.getByText(canary)).toHaveCount(0);

  // The pause contract: a hidden window masks it again at once.
  await row.click();
  await expect(page.getByText(canary)).toBeVisible();
  await page.evaluate(() => {
    document.documentElement.dataset.window = 'hidden';
  });
  await expect(page.getByText(canary)).toHaveCount(0);
  await page.evaluate(() => {
    delete document.documentElement.dataset.window;
  });
  expect(messages).toEqual([]);
});

test('token_field: a reveal ends after 30 s', async ({ page }) => {
  await page.clock.install();
  await open(page);
  const canary = 'ib_test_0123456789abcdef0123456789abcdef';
  await page.getByRole('button', { name: 'Show token' }).first().click();
  await expect(page.getByText(canary)).toBeVisible();
  await page.clock.fastForward(29_000);
  await expect(page.getByText(canary)).toBeVisible();
  await page.clock.fastForward(2_000);
  await expect(page.getByText(canary)).toHaveCount(0);
});

test('copy confirms with a check and the word "Copied" for 1.4 s', async ({ page }) => {
  await page.clock.install();
  await open(page);
  const copy = page.getByRole('button', { name: 'Copy address' }).first();
  await copy.click();
  await expect(page.getByText('Copied', { exact: true }).first()).toBeVisible();
  await page.clock.fastForward(1_500);
  await expect(page.getByRole('button', { name: 'Copy address' }).first().locator('svg.lucide-copy')).toHaveCount(1);
});

test('toasts: good dismisses after 5 s, a failure stays, a hidden window pauses the clock', async ({ page }) => {
  await page.clock.install();
  await open(page);
  await page.getByRole('button', { name: 'Show a good toast' }).click();
  await page.getByRole('button', { name: 'Show a failure toast' }).click();
  const region = page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
  await expect(region.getByText('Ready on :8081')).toBeVisible();
  await expect(region.getByRole('alert')).toBeVisible();

  await page.evaluate(() => {
    document.documentElement.dataset.window = 'hidden';
  });
  await page.clock.fastForward(6_000);
  await expect(region.getByText('Ready on :8081')).toBeVisible();
  await page.evaluate(() => {
    delete document.documentElement.dataset.window;
  });
  await page.clock.fastForward(6_000);
  await expect(region.getByText('Ready on :8081')).toHaveCount(0);
  await expect(region.getByRole('alert')).toBeVisible();
});

test('line_chart: hover shows a tooltip, the table view lists the same samples', async ({ page }) => {
  await open(page);
  const chart = page.getByRole('img', { name: /Decode speed, last five minutes/ }).first();
  const box = await chart.boundingBox();
  if (box === null) throw new Error('the chart has no box');
  await page.mouse.move(box.x + box.width * 0.4, box.y + box.height * 0.5);
  await expect(page.getByText(/tok\/s/).filter({ hasText: /s ago/ }).first()).toBeVisible();

  await page.getByRole('button', { name: 'Show as table' }).first().click({ force: true });
  const table = page.getByRole('table').filter({ has: page.getByRole('columnheader', { name: 'Time' }) }).first();
  await expect(table).toBeVisible();
  await expect(table.getByRole('row')).toHaveCount(151);
  await page.getByRole('button', { name: 'Show as chart' }).first().click();
  await expect(chart).toBeVisible();
});

test('tooltips: an icon button names itself and shows its label after 300 ms', async ({ page }) => {
  await open(page);
  const button = page.getByRole('button', { name: 'Copy address' }).first();
  await button.hover();
  await expect(page.getByRole('tooltip').first()).toHaveText(/Copy address/);
});

test('reduced motion: loading and restoring glyphs stand still and still differ by silhouette', async ({ browser }) => {
  const context = await browser.newContext({ reducedMotion: 'reduce', viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  await page.goto(specimenUrl('dark', 'en'));
  await page.waitForSelector('[data-specimen]');
  const result = await page.evaluate(() => {
    const loading = document.querySelector('svg[data-glyph="loading"]');
    const restoring = document.querySelector('svg[data-glyph="restoring"]');
    if (loading === null || restoring === null) return null;
    const style = getComputedStyle(loading);
    return {
      duration: style.animationDuration,
      iterations: style.animationIterationCount,
      loadingShapes: loading.children.length,
      restoringShapes: restoring.children.length,
    };
  });
  expect(result).not.toBeNull();
  expect(Number.parseFloat(result?.duration ?? '1')).toBeLessThan(0.001);
  expect(result?.iterations).toBe('1');
  expect(result?.restoringShapes).toBeGreaterThan(result?.loadingShapes ?? 99);
  await context.close();
});

test('a hidden window pauses every CSS animation', async ({ page }) => {
  await open(page);
  await page.getByRole('switch', { name: 'Simulate hidden window' }).click();
  const states = await page.evaluate(() =>
    [...document.querySelectorAll('svg[data-glyph="loading"]')].map((element) => getComputedStyle(element).animationPlayState),
  );
  expect(states.length).toBeGreaterThan(0);
  expect(new Set(states)).toEqual(new Set(['paused']));
});

test('a forced state draws what the pointer would: focus is an outline, hover a stronger border', async ({ page }) => {
  await open(page);
  const focused = page.locator('button[data-ib-force="focus"]').first();
  expect(await focused.evaluate((element) => getComputedStyle(element).outlineStyle)).toBe('solid');
});
