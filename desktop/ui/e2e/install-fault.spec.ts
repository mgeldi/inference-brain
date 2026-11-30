import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, ready, refuseNext, watch } from './helpers.ts';

// An install that stops for a reason the product names (the package is not on the index, the disk
// is full, the Python is too new): the toast says the cause in the window's language, offers the
// logs, and shows no path and no "exit status". The plan dialog of an engine whose Python the PC
// does not have says the same, instead of a raw sentence.

const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const dialog = (page: Page): Locator => page.getByRole('dialog');

/** What the product's own English says; the window must not show it when it has words of its own. */
const RAW = 'Installing the packages failed: this version was not found in the package index';

const WORDS = {
  package_not_found: {
    en: { title: 'vLLM could not be installed', body: 'This version was not found in the package index. Details are in the logs.', action: 'Open logs' },
    de: { title: 'vLLM ließ sich nicht installieren', body: 'Diese Version wurde im Paketindex nicht gefunden. Details stehen in den Logs.', action: 'Logs öffnen' },
  },
  disk_full: {
    en: { title: 'vLLM could not be installed', body: 'Not enough disk space. Free some space and try again.', action: 'Open logs' },
    de: { title: 'vLLM ließ sich nicht installieren', body: 'Nicht genug Speicherplatz. Platz schaffen und es erneut versuchen.', action: 'Logs öffnen' },
  },
} as const;

async function startInstall(page: Page, lang: 'en' | 'de'): Promise<void> {
  await page.goto(`/?scenario=ready&lang=${lang}#/engines`);
  await ready(page);
  await page.locator('[data-row="missing:vllm"]').getByRole('button', { name: lang === 'en' ? 'Install' : 'Installieren', exact: true }).click();
  await expect(dialog(page)).toBeVisible();
}

for (const lang of ['en', 'de'] as const) {
  for (const code of ['package_not_found', 'disk_full'] as const) {
    test(`a failed install says ${code} in ${lang}, offers the logs and shows no path`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await startInstall(page, lang);
      await refuseNext(page, RAW, 'job', undefined, { error_code: code });
      await dialog(page).getByRole('button', { name: lang === 'en' ? 'Install' : 'Installieren', exact: true }).click();

      const words = WORDS[code][lang];
      await expect(toasts(page)).toContainText(words.title);
      await expect(toasts(page)).toContainText(words.body);
      expect(await toasts(page).innerText()).not.toMatch(/[{}]|exit status|\/tmp|staging|\.log\b/);
      if (lang === 'en') expect(await toasts(page).innerText()).not.toContain(RAW);

      await toasts(page).getByRole('button', { name: words.action }).click();
      await expect.poll(() => calls(page)).toContain('shell.openLogs');
      expect(seen.problems).toEqual([]);
    });
  }
}

test('a failed install without a cause the window has words for shows the daemon’s sentence and still offers the logs', async ({ page }) => {
  await startInstall(page, 'en');
  await refuseNext(page, 'The installer said something new.', 'job', undefined, { error_code: 'a_cause_from_a_newer_product' });
  await dialog(page).getByRole('button', { name: 'Install', exact: true }).click();

  await expect(toasts(page)).toContainText('vLLM could not be installed');
  await expect(toasts(page)).toContainText('The installer said something new.');
  await expect(toasts(page).getByRole('button', { name: 'Open logs' })).toBeVisible();
});

test('the install dialog says the plan in plain words in German', async ({ page }) => {
  await startInstall(page, 'de');
  await expect(dialog(page)).toContainText('Auf diesem PC muss Python 3.11 bis 3.14 installiert sein.');
  await expect(dialog(page)).toContainText('Die Installation lädt die Engine und die benötigten NVIDIA-Bibliotheken aus dem Python-Paketindex (PyPI) herunter. Das sind mehrere Gigabyte.');
  await expect(dialog(page)).toContainText('Die Engine bekommt eine eigene Python-Umgebung im Datenordner von Inference Brain; das eigene Python bleibt unverändert.');
  expect(await dialog(page).innerText()).not.toMatch(/PyPI during|qualification|withheld/);
});
