import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, settled } from './helpers.ts';

// The screens of the owner's Windows PC that `windows-models.spec.ts` does not open, under the
// `windows` scenario: the product the installed daemon serves there (os `windows`, its places below
// %LOCALAPPDATA%, the control socket below %ProgramData%, no CPU power meter, a board that names the
// engine and no memory of it). Each test says what a Linux document would have hidden.

async function open(page: Page, route: string, lang: 'en' | 'de' = 'en'): Promise<Locator> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=windows&lang=${lang}&mode=simple&theme=dark#${route}`);
  await ready(page);
  await settled(page);
  return page.getByRole('main');
}

const section = (page: Page, id: string): Locator => page.locator(`section[aria-labelledby="${id}"]`);
const row = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);

test('Home: the memory card draws the model by the share the daemon attributed, with no word about the driver', async ({ page }) => {
  await open(page, '/');
  const memory = page.getByRole('main').locator('section:has(#home-memory)');
  await expect(memory).toContainText('30.1 / 31.8 GB');
  // Windows names no memory of the model's processes; the daemon attributes what the load took.
  await expect(memory).toContainText('Model');
  await expect(memory).toContainText('27.8');
  await expect(memory).not.toContainText('driver');
  expect(await overflow(page)).toBe(0);
});

test('the sidebar meter draws the model’s share of both pools and no CPU figure', async ({ page }) => {
  await open(page, '/');
  const meter = page.getByRole('complementary').getByRole('link', { name: /^Memory:/ });
  await expect(meter).toHaveAccessibleName(/^Memory: GPU 30\.1 of 31\.8 GB; system memory 55\.1 of 93\.6 GB/);
  // Windows names no memory of the model's processes; the daemon's share of the load is the model's.
  await expect(meter.getByRole('img', { name: /^GPU memory: 30\.1 of 31\.8 GB in use, the model holds 27\.8/ })).toBeVisible();
  await expect(meter.getByRole('img', { name: /^System memory: 55\.1 of 93\.6 GB in use, the model holds 24\.4/ })).toBeVisible();
  await expect(meter.locator('[data-meter-legend-unattributed]')).toHaveCount(0);
  await expect(meter).not.toContainText(' W');
});

test('Activity: speed is shown, and energy is the GPU alone because Windows has no CPU meter', async ({ page }) => {
  const main = await open(page, '/activity');
  await expect(main).toContainText('Answer speed (decoding, main model)');
  await expect(main).toContainText('tokens per second on average');
  await expect(main).toContainText('This PC does not report the CPU\'s power, so the total is the GPU alone.');
  await expect(main).toContainText('GPU only');
  await expect(main).toContainText('Watts, GPU, as the driver reports it');
});

test('Energy: the CPU column says "Not reported on this PC" and the total is the GPU', async ({ page }) => {
  const main = await open(page, '/energy');
  // The line under the title names only what this PC measures.
  await expect(main.getByText('What the GPU used and what it cost', { exact: true })).toBeVisible();
  await expect(main).toContainText('This PC does not report the CPU\'s power, so the total is the GPU alone.');
  await expect(main.getByText('Not reported on this PC').first()).toBeVisible();
  await expect(main).toContainText('Cost, GPU');
});

test('Settings: GPU lending, the models folder and the API speak of this Windows PC', async ({ page }) => {
  await open(page, '/settings');
  await expect(row(page, 'lending-now')).toContainText('Nothing is lent.');
  // The models folder is below %LOCALAPPDATA%, never a Linux place.
  // No user name on the screen (WIN-257): the home folder is abbreviated.
  await expect(page.getByRole('main')).toContainText('%USERPROFILE%\\AppD');
  await expect(page.getByRole('main')).not.toContainText('C:\\Users\\user');
  await expect(page.getByRole('main')).not.toContainText('~/.local');
  await expect(page.getByRole('main')).not.toContainText('XDG_RUNTIME_DIR');
  // The API examples (Expert) are PowerShell with the per-user socket below %ProgramData%.
  await page.goto('/?scenario=windows&lang=en&mode=expert&theme=dark#/settings');
  await ready(page);
  const api = page.locator('#api');
  await expect(api).toContainText('Invoke-RestMethod');
  await expect(api).toContainText("$env:INFERENCE_BRAIN_SOCKET = 'C:\\ProgramData\\IB-3f2a9c1e5b7d40a8c6e2f914\\control.sock'");
  await expect(api).toContainText('ib.exe');
  await expect(api).not.toContainText('curl ');
});

test('Roles: no role is assigned on this PC, and the page says how to add one', async ({ page }) => {
  const main = await open(page, '/roles');
  await expect(main).toContainText('No roles yet');
  await expect(main.getByRole('button', { name: 'Add role' }).first()).toBeEnabled();
});

test('Setup: the done step names the running model and the check step reads this PC', async ({ page }) => {
  const main = await open(page, '/wizard');
  // The board names no memory of the model; the daemon's bound of its holding still puts it on the card.
  await expect(main.getByRole('heading', { level: 1 })).toHaveText('Swift 1.5 IQ3_S is running on the graphics card');
  await page.getByRole('button', { name: /Check this PC/ }).click();
  await expect(main).toContainText('NVIDIA GeForce RTX 5090');
  await expect(main).toContainText('621.14');
  // vLLM installs natively on this PC, so no engine needs WSL2 and the step has no row for it: the
  // hardware read lists no WSL tool, and a row read from it said "Not set up" on every Windows PC.
  await expect(main).not.toContainText('WSL2');
});

test('Setup: the check step says WSL2 as the guided setup of an engine that needs it detected it', async ({ page }) => {
  await page.goto('/?scenario=ready&lang=en&platform=windows&legacywsl=1&mode=simple#/wizard');
  await ready(page);
  await settled(page);
  const main = page.getByRole('main');
  await page.getByRole('button', { name: /Check this PC/ }).click();
  await expect(main).toContainText('WSL2');
  await expect(main).toContainText('WSL 2.6 with Ubuntu 24.04');
});

test('Hugging Face: the panel searches and draws a result against this card', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto('/?scenario=windows&lang=en&mode=simple&theme=dark&hf=fast#/models');
  await ready(page);
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
  const panel = page.getByRole('dialog');
  await expect(panel).toBeVisible();
  await panel.getByRole('tab').last().click();
  await expect(panel.getByRole('search')).toBeVisible();
  await panel.getByRole('searchbox').fill('aster');
  await panel.getByRole('searchbox').press('Enter');
  const row = panel.getByRole('region', { name: 'Search results' }).getByRole('listitem').first();
  await expect(row).toContainText('Q5_K_M');
  await expect(row.getByRole('img')).toHaveAttribute('aria-label', /is chosen for this PC/);
  // The panel checks the file against the card; where the model stands is the Models screen's verdict.
  await expect(row).toContainText('File fits the graphics card');
});

test('the sidebar says the running model is on the GPU, as on Linux', async ({ page }) => {
  await open(page, '/');
  await expect(page.getByRole('complementary')).toContainText('Ready · GPU · :8081');
});

test('Home: the speed card shows the running model\'s answer speed', async ({ page }) => {
  await open(page, '/');
  const speed = section(page, 'home-speed');
  await expect(speed).toContainText('tokens per second');
  await expect(speed).toContainText('≈ 128');
});
