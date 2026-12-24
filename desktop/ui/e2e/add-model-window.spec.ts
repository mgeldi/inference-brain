import { expect, test, type Locator, type Page } from '@playwright/test';

import { THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath } from './helpers.ts';

// The "Add a model" window: one search over the listed models and Hugging Face, the page of a listed
// model, and engines that cannot run on this PC. The download itself is in `huggingface.spec.ts`.
// Screenshots go to target/desktop-shots/add-model/.

async function openWindow(page: Page, query: string): Promise<Locator> {
  await page.goto(`/?${query}#/models`);
  await ready(page);
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
  const panel = page.getByRole('dialog');
  await expect(panel.getByRole('searchbox')).toBeVisible();
  return panel;
}

/** The PC gets a card Basalt does not run on, as the library reports an older NVIDIA card: the route still says it can be installed. */
async function withoutBlackwell(page: Page): Promise<void> {
  await page.evaluate(async () => {
    interface Snapshot { support: { backend: string; hardware_compatibility?: string }[]; runtimes: { backend: string }[] }
    const api = Reflect.get(window, 'ibFixture') as { productSnapshot: () => Promise<Snapshot>; push: (event: unknown) => void };
    const snapshot = await api.productSnapshot();
    api.push({ kind: 'product', snapshot: { ...snapshot,
      runtimes: snapshot.runtimes.filter((runtime) => runtime.backend !== 'basalt'),
      support: snapshot.support.map((row) => (row.backend === 'basalt' ? { ...row, hardware_compatibility: 'incompatible_gpu' } : row)) } });
  });
}

const searches = async (page: Page): Promise<number> => (await calls(page)).filter((call) => call === 'dispatch search_models').length;

test('an engine that cannot run here is not in the list, and greyed with its reason everywhere else', async ({ page }) => {
  const panel = await openWindow(page, 'scenario=ready&lang=en');
  await withoutBlackwell(page);
  await expect(panel.getByText(/models? (is|are) not shown because/)).toBeVisible();
  await expect(panel.locator('[data-ib-row]').first()).toBeVisible();
  await expect(panel.getByRole('listitem').filter({ hasText: 'Basalt' })).toHaveCount(0);

  await panel.getByRole('combobox', { name: 'Engine' }).click();
  const option = page.getByRole('option', { name: /^Basalt/ });
  await expect(option).toHaveAttribute('aria-disabled', 'true');
  await expect(option).toContainText('does not run on this graphics card.');
  await expect(page.getByRole('option').last()).toHaveText(/^Basalt/);
  await page.keyboard.press('Escape');

  await panel.getByRole('searchbox').fill('ernie');
  await expect(panel.getByText('“ernie” is listed only for engines that do not run here. Basalt does not run on this graphics card.')).toBeVisible();

  await panel.getByRole('searchbox').fill('qwen4');
  await panel.getByRole('button', { name: 'Qwen4-35B-A3B', exact: true }).click();
  await expect(panel.getByRole('radio', { name: /^Basalt/ })).toBeDisabled();
  await expect(panel.getByText('Basalt does not run on this graphics card.')).toBeVisible();

  await panel.getByRole('button', { name: 'Close' }).last().click();
  await page.getByRole('button', { name: 'Browse by engine' }).click();
  await expect(page.getByRole('menuitem', { name: /^Basalt/ })).toHaveAttribute('aria-disabled', 'true');
});

test('listed models and Hugging Face answer on one page, and only Enter asks Hugging Face', async ({ page }) => {
  const panel = await openWindow(page, 'scenario=ready&lang=en&hf=fast');
  await expect(panel.getByRole('searchbox')).toBeFocused();
  await panel.getByRole('searchbox').fill('a3b');
  await expect(panel.getByRole('region', { name: 'Ready to use' })).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Search Hugging Face for “a3b”' })).toBeVisible();
  expect(await searches(page)).toBe(0);
  await panel.getByRole('searchbox').press('Enter');
  await expect(panel.getByRole('region', { name: 'Search results' })).toBeInViewport();
  await expect(panel.getByRole('region', { name: 'Ready to use' })).toBeVisible();
  await expect(panel.getByRole('button', { name: /^Show all \d+$/ })).toBeVisible();
  expect(await searches(page)).toBe(1);
});

test('a listed model keeps the list, the text and the hits behind it, and gives the focus back to its row', async ({ page }) => {
  const panel = await openWindow(page, 'scenario=ready&lang=en&hf=fast');
  await panel.getByRole('searchbox').fill('a3b');
  await panel.getByRole('searchbox').press('Enter');
  await expect(panel.getByRole('region', { name: 'Search results' })).toBeVisible();
  const row = panel.getByRole('button', { name: 'Qwen4-35B-A3B', exact: true });
  await row.click();
  await expect(panel.getByRole('heading', { level: 3, name: 'Qwen4-35B-A3B' })).toBeFocused();
  await panel.getByRole('radio', { name: 'Uncensored', exact: true }).click();
  await expect(panel.getByText(/Uncensored.*\.(gguf|basalt)$/)).toBeVisible();
  await panel.getByRole('button', { name: 'Back to the list' }).click();
  await expect(row).toBeFocused();
  await expect(panel.getByRole('searchbox')).toHaveValue('a3b');
  await expect(panel.getByRole('region', { name: 'Search results' })).toBeVisible();
});

test('the arrow keys walk from the field through the rows, and Esc empties the field before it closes the window', async ({ page }) => {
  const panel = await openWindow(page, 'scenario=ready&lang=en');
  const field = panel.getByRole('searchbox');
  await field.fill('qwen');
  await field.press('ArrowDown');
  await expect(panel.locator('[data-ib-row]').first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(panel.locator('[data-ib-row]').nth(1)).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await expect(field).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(field).toHaveValue('');
  await expect(panel).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
});

test('a link opens its file, a path opens the form, and neither a path nor a foreign link is sent anywhere', async ({ page }) => {
  const panel = await openWindow(page, 'scenario=ready&lang=en&hf=fast');
  const field = panel.getByRole('searchbox');
  await field.fill('https://huggingface.co/datasets/acme-labs/words');
  await field.press('Enter');
  await expect(panel.getByText('This link does not lead to a Hugging Face model.')).toBeVisible();
  await field.fill('C:\\models\\my-model.gguf');
  await field.press('Enter');
  await expect(panel.getByRole('textbox', { name: /Model file or folder/ })).toHaveValue('C:\\models\\my-model.gguf');
  await panel.getByRole('button', { name: 'Back to the list' }).click();
  expect(await searches(page)).toBe(0);
  await field.fill('https://huggingface.co/acme-labs/Aster-35B-A3B-GGUF/blob/main/aster-35b-a3b-Q6_K.gguf');
  await field.press('Enter');
  await expect(panel.getByRole('heading', { level: 3, name: 'Aster-35B-A3B-GGUF' })).toBeVisible();
  await expect(panel.getByRole('radio', { checked: true })).toContainText('Q6_K');
});

test('a search that fails leaves the listed models in place', async ({ page }) => {
  const panel = await openWindow(page, 'scenario=ready&lang=en&hf=fast');
  await refuseNext(page, 'cannot reach `huggingface.co`', 'job');
  await panel.getByRole('searchbox').fill('qwen');
  await panel.getByRole('searchbox').press('Enter');
  await expect(panel.getByRole('alert')).toContainText('cannot reach `huggingface.co`');
  await expect(panel.getByRole('button', { name: 'Qwen4-35B-A3B', exact: true })).toBeVisible();
});

for (const theme of THEMES) {
  for (const lang of ['en', 'de', 'xx'] as const) {
    test(`the list and a model in ${theme} and ${lang} fit every window, clean`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: theme });
      const panel = await openWindow(page, `scenario=ready&lang=${lang}&theme=${theme}&hf=fast`);
      for (const view of ['list', 'model']) {
        if (view === 'model') {
          await panel.getByRole('searchbox').fill('qwen4');
          await panel.locator('[data-ib-row]').first().click();
          await expect(panel.getByRole('radio').first()).toBeVisible();
        }
        for (const [width, height] of [[1440, 900], [900, 600], [800, 520], [390, 800]] as const) {
          await page.setViewportSize({ width, height });
          await settled(page);
          expect(await overflow(page), `${view} ${String(width)}`).toBeLessThanOrEqual(0);
          await page.screenshot({ path: shotPath('add-model', 'add-model', `${view}-${String(width)}-${theme}-${lang}`) });
        }
        await page.setViewportSize({ width: 1440, height: 900 });
        await settled(page);
        expect(await seriousViolations(page), view).toEqual([]);
      }
    });
  }
}

test('the models folder opens from the head of the page', async ({ page }) => {
  await page.goto('/?scenario=ready&lang=en#/models');
  await ready(page);
  await page.getByRole('button', { name: 'Open models folder' }).click();
  expect(await calls(page)).toContain('shell.openModelsFolder');
});
