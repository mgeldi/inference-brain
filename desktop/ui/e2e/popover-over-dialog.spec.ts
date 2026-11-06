import { expect, test, type Page } from '@playwright/test';

import { ready, settled, shotPath } from './helpers.ts';

// A menu or a select opened inside a dialog is drawn above the dialog's scrim (`--ib-z-popover` is
// above `--ib-z-scrim`) and can be used with the mouse. The two dialogs of the app that hold a select:
// the price dialog of Activity (its currency) and the adopt dialog of Engines (its engine). The
// pictures of the open menus go to target/desktop-shots/popover-over-dialog/ at 1280 x 800.

test.use({ viewport: { width: 1280, height: 800 } });

async function open(page: Page, route: string, query: string): Promise<void> {
  await page.goto(`/?${query}&theme=dark&lang=en#/${route}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

test.describe('a_select_in_a_dialog_is_usable_with_the_mouse', () => {
  test("the price dialog's currency: the menu is on top, and a click on an option takes it", async ({ page }) => {
    await open(page, 'activity', 'scenario=ready');
    await page.getByRole('button', { name: 'Change' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    const currency = dialog.getByRole('combobox', { name: 'Currency' });
    await expect(currency).toContainText('EUR');

    await currency.click();
    await expect(page.getByRole('option', { name: 'USD' })).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('popover-over-dialog', 'popover-over-dialog', 'price-currency-open') });

    await page.getByRole('option', { name: 'USD' }).click();
    await expect(currency).toContainText('USD');
    await expect(dialog).toBeVisible();
  });

  test("the adopt dialog's engine: the menu is on top, and a click on an option takes it", async ({ page }) => {
    await open(page, 'engines', 'scenario=empty');
    await page.getByRole('heading', { level: 1 }).locator('xpath=ancestor::div[2]').getByRole('button').click();
    const dialog = page.getByRole('dialog');
    const engine = dialog.getByRole('combobox', { name: 'Engine' });
    await expect(engine).toContainText('llama.cpp');

    await engine.click();
    await expect(page.getByRole('option', { name: 'Strata', exact: true })).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('popover-over-dialog', 'popover-over-dialog', 'adopt-engine-open') });

    await page.getByRole('option', { name: 'Strata', exact: true }).click();
    await expect(engine).toContainText('Strata');
    await expect(dialog).toBeVisible();
  });

  test('a menu of the page itself still opens above the page, and the toast layer stays above it', async ({ page }) => {
    await open(page, 'engines', 'scenario=ready');
    await page.locator('[data-row]').first().getByRole('button', { name: /More actions/ }).click();
    await expect(page.getByRole('menuitem').first()).toBeVisible();
    const layers = await page.evaluate(() => {
      const token = (name: string): number => Number(getComputedStyle(document.documentElement).getPropertyValue(name));
      return { scrim: token('--ib-z-scrim'), popover: token('--ib-z-popover'), toast: token('--ib-z-toast'), tooltip: token('--ib-z-tooltip') };
    });
    expect(layers.scrim).toBeLessThan(layers.popover);
    expect(layers.popover).toBeLessThan(layers.toast);
    expect(layers.toast).toBeLessThan(layers.tooltip);
  });
});
