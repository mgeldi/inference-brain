import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// A llama.cpp build that runs on the processor although the PC has a card says so, plainly and with
// the reason, and offers the build that would use the card; the old build stays (a tracker item of
// the self-test, ob1a). The fixture plays it with `facts=cpubuild`: the llama.cpp build of the
// `ready` scenario is the product's own processor build on a PC with an NVIDIA card. The Engines
// screen shows it on the row and in the side panel, the install decision is the ordinary plan
// dialog for exactly that build, and the wizard's engine step says it on the card of the installed
// engine. Pictures go to target/desktop-shots/ob1a/.

const row = (page: Page, key: string): Locator => page.locator(`[data-row="${key}"]`);
const dialog = (page: Page): Locator => page.getByRole('dialog');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });

async function openEngines(page: Page, lang: 'en' | 'de'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&facts=cpubuild&lang=${lang}&theme=dark#/engines`);
  await ready(page);
  await expect(row(page, 'llama-cpp-b11960')).toBeVisible();
}

test.describe('the Engines screen', () => {
  test('says a build runs on the processor, why, and offers the build that uses the card', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await page.setViewportSize({ width: 1440, height: 900 });
    await openEngines(page, 'en');
    const llama = row(page, 'llama-cpp-b11960');
    await expect(llama.locator('[data-compute="processor"]')).toHaveText('Runs on the processor here');
    await expect(llama.locator('[data-compute="processor"]')).toHaveAttribute('title', /processor build, so the graphics card of this PC is not used/);
    await expect(llama.getByRole('button', { name: 'Switch to the CUDA build' })).toBeVisible();
    // Only the product's own llama.cpp build is asked: an adopted one and another engine say nothing.
    await expect(row(page, 'llama-cpp-mtp-fix').locator('[data-compute]')).toHaveCount(0);
    await expect(row(page, 'llama-cpp-tq-0.3.1').locator('[data-compute]')).toHaveCount(0);
    await expect(row(page, 'strata-0.9.2').locator('[data-compute]')).toHaveCount(0);
    await llama.locator('button[title]').first().click();
    const panel = page.locator('[data-compute="processor"]').last();
    await expect(panel).toContainText('Runs on the processor here');
    await expect(panel).toContainText('This is the processor build, so the graphics card of this PC is not used.');
    await expect(panel).toContainText('The current build is kept; Roll back restores it.');
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'engines-processor-switch', 'en') });
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('in German', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await openEngines(page, 'de');
    const llama = row(page, 'llama-cpp-b11960');
    await expect(llama.locator('[data-compute="processor"]')).toHaveText('Läuft hier auf dem Prozessor');
    await expect(llama.getByRole('button', { name: 'Auf die CUDA-Variante wechseln' })).toBeVisible();
    await llama.locator('button[title]').first().click();
    await expect(page.locator('[data-compute="processor"]').last()).toContainText('Das ist die Prozessor-Variante');
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'engines-processor-switch', 'de') });
  });

  test('the switch looks up exactly that build, installs it beside the old one and keeps the old one', async ({ page }) => {
    await openEngines(page, 'en');
    const llama = row(page, 'llama-cpp-b11960');
    await llama.getByRole('button', { name: 'Switch to the CUDA build' }).click();
    await expect(dialog(page)).toContainText('Switch llama.cpp to the CUDA build');
    await expect(dialog(page).locator('[data-plan-build="cuda"]')).toContainText('CUDA, made for the NVIDIA graphics card of this PC');
    await expect(dialog(page)).toContainText('The current build is kept; Roll back restores it.');
    await expect(dialog(page)).toContainText(/156\.4\sMB/);
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'engines-switch-dialog', 'en') });
    await dialog(page).getByRole('button', { name: 'Switch', exact: true }).click();
    await expect(dialog(page)).toHaveCount(0);
    expect((await calls(page)).filter((call) => call.startsWith('dispatch '))).toContain('dispatch install_runtime');

    await expect(toasts(page)).toContainText('is installed', { timeout: 10_000 });
    // The new build uses the card: no line about the processor, no switch to offer.
    await expect(llama.locator('[data-compute]')).toHaveCount(0);
    await expect(llama.getByRole('button', { name: /Switch to/ })).toHaveCount(0);
    // The build that ran on the processor is a roll back away.
    await llama.getByRole('button', { name: /More actions/ }).click();
    await expect(page.getByRole('menuitem', { name: 'Roll back to b11960' })).toBeEnabled();
  });
});

/** The product's own processor build of llama.cpp is installed (the fixture plays the install), and the wizard's engine step is open. */
async function openWizardWithProcessorBuild(page: Page, lang: 'en' | 'de'): Promise<Locator> {
  await page.setViewportSize({ width: 1280, height: 1200 });
  await page.emulateMedia({ colorScheme: 'dark' });
  // The library has no recommendation here (`pairs=off`): an engine and no model resume at the model step.
  await page.goto(`/?scenario=empty&facts=cpubuild&pairs=off&lang=${lang}&theme=dark#/models`);
  await ready(page);
  await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch(action: unknown): Promise<string> };
    await api.dispatch({
      action: 'install_runtime',
      plan: {
        id: 'llama-cpp',
        backend: 'llama-cpp',
        label: 'llama.cpp cpu (b11960)',
        version: 'b11960',
        platform: 'linux',
        architecture: 'x86_64',
        source: { kind: 'archive', url: 'https://downloads.example.org/llama.tar.gz', sha256: '0'.repeat(64), format: 'tar_gz', executable: 'llama-server', required_files: [], strip_components: 1 },
        validation_args: ['--version'],
        known_download_bytes: 22_686_210,
        requirements: [],
        variant: 'cpu',
      },
    });
  });
  await expect
    .poll(() => page.evaluate(async () => ((await (Reflect.get(window, 'ibFixture') as { productSnapshot(): Promise<{ runtimes: unknown[] }> }).productSnapshot()).runtimes.length)))
    .toBe(1);
  await page.evaluate(() => {
    window.location.hash = '#/wizard';
  });
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/Choose a model|Modell wählen/);
  await page.locator('footer').getByRole('button').first().click();
  const llama = page.locator('[role="radio"][value="llama-cpp"]');
  await expect(llama).toBeVisible();
  return llama;
}

test.describe('after a roll back', () => {
  test('the offer is to go back to the build that was kept, not to install it again (which the product refuses)', async ({ page }) => {
    await openEngines(page, 'en');
    const llama = row(page, 'llama-cpp-b11960');
    await llama.getByRole('button', { name: 'Switch to the CUDA build' }).click();
    await dialog(page).getByRole('button', { name: 'Switch', exact: true }).click();
    await expect(toasts(page)).toContainText('is installed', { timeout: 10_000 });
    await expect(llama.locator('[data-compute]')).toHaveCount(0);

    // The person rolls back to the processor build: the row is a processor build again.
    await llama.getByRole('button', { name: /More actions/ }).click();
    await page.getByRole('menuitem', { name: 'Roll back to b11960' }).click();
    await expect(llama.locator('[data-compute="processor"]')).toHaveText('Runs on the processor here');
    // The CUDA build is the revision that was kept, so the button goes back to it: no plan dialog, no install.
    const back = llama.getByRole('button', { name: 'Roll back to the CUDA build' });
    await expect(back).toBeVisible();
    await expect(llama.getByRole('button', { name: 'Switch to the CUDA build' })).toHaveCount(0);
    await llama.locator('button[title]').first().click();
    await expect(page.locator('[data-compute="processor"]').last()).toContainText('still there from before the roll back');
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'engines-roll-back-offer', 'en') });
    const installs = (await calls(page)).filter((call) => call === 'dispatch install_runtime').length;
    await back.click();
    await expect(dialog(page)).toHaveCount(0);
    await expect(llama.locator('[data-compute]')).toHaveCount(0);
    expect((await calls(page)).filter((call) => call === 'dispatch install_runtime')).toHaveLength(installs);
    expect((await calls(page)).filter((call) => call === 'dispatch rollback_runtime')).toHaveLength(2);
  });

  test('in German', async ({ page }) => {
    await openEngines(page, 'de');
    const llama = row(page, 'llama-cpp-b11960');
    await llama.getByRole('button', { name: 'Auf die CUDA-Variante wechseln' }).click();
    await dialog(page).getByRole('button', { name: 'Wechseln', exact: true }).click();
    await expect(llama.locator('[data-compute]')).toHaveCount(0, { timeout: 10_000 });
    await llama.getByRole('button', { name: /Weitere Aktionen/ }).click();
    await page.getByRole('menuitem', { name: 'Zurück auf b11960' }).click();
    await expect(llama.getByRole('button', { name: 'Zurück auf die CUDA-Variante' })).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'engines-roll-back-offer', 'de') });
  });
});

test.describe('the wizard', () => {
  test('says on the card of the installed engine that it runs on the processor, and offers the switch', async ({ page }) => {
    const llama = await openWizardWithProcessorBuild(page, 'en');
    await expect(llama.locator('[data-compute="llama-cpp"]')).toContainText('Runs on the processor here');
    await expect(llama.locator('[data-compute="llama-cpp"]')).toContainText('This is the processor build');
    const switchButton = page.locator('footer').getByRole('button', { name: 'Switch to the CUDA build' });
    await expect(switchButton).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'wizard-processor-switch', 'en') });
    await switchButton.click();
    await expect.poll(async () => (await calls(page)).filter((call) => call === 'dispatch install_runtime').length).toBe(2);
    await expect(llama.locator('[data-compute]')).toHaveCount(0, { timeout: 15_000 });
    await expect(page.locator('footer').getByRole('button', { name: /Switch to/ })).toHaveCount(0);
  });

  test('in German', async ({ page }) => {
    const llama = await openWizardWithProcessorBuild(page, 'de');
    await expect(llama.locator('[data-compute="llama-cpp"]')).toContainText('Läuft hier auf dem Prozessor');
    await expect(page.locator('footer').getByRole('button', { name: 'Auf die CUDA-Variante wechseln' })).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'wizard-processor-switch', 'de') });
  });
});
