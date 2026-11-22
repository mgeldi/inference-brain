import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Linux builds Edge0, PolyStrata and NInfer from pinned source on the PC. The row of a missing one offers
// the install; the plan says that the source comes down, is built here and is checked, and what the PC
// must have; the running job has a stage of its own, with no percent and no bar; and a PC that lacks a
// tool is refused in words that name it. The words are quoted from the catalogs.
//   <screen>-<lang>.png in target/desktop-shots/linux-src/: the states a person meets.

type Lang = 'en' | 'de';

const WORDS = {
  en: {
    install: 'Install',
    setUp: 'Set up Edge0',
    installNow: 'Install the tested version',
    adopt: 'Adopt existing…',
    title: 'Install Edge0 0.3.0',
    intro: 'Inference Brain downloads the source, builds it on this PC, checks it and keeps it for itself. No model is loaded.',
    needs: ['CUDA Toolkit 13 (nvcc), CMake 3.24 or newer, Ninja and a C++ compiler must be installed on this PC.', 'Inference Brain installs none of them.'],
    built: 'Inference Brain downloads the engine’s source and builds it on this PC.',
    panelIntro: 'Edge0 is not installed. Inference Brain installs the tested version: it downloads the source, builds it on this PC, checks it and keeps it in its own folder. No model is loaded.',
    downloads: 'it downloads it, checks it',
    from: 'codeload.github.com, github.com',
    contacts: 'Contacts codeload.github.com, github.com',
    building: 'Building on this PC',
    cancel: 'Cancel',
    installed: 'Edge0 0.3.0 is installed',
    cancelledTitle: 'Install of Edge0 cancelled',
    cancelledBody: 'Nothing was kept. A new try downloads the source again and builds from the start.',
    failedTitle: 'Edge0 could not be installed',
    logs: 'Open logs',
    gone: 'Cannot be installed automatically',
  },
  de: {
    install: 'Installieren',
    setUp: 'Edge0 einrichten',
    installNow: 'Getestete Version installieren',
    adopt: 'Vorhandene übernehmen …',
    title: 'Edge0 0.3.0 installieren',
    intro: 'Inference Brain lädt den Quellcode herunter, baut ihn auf diesem PC, prüft das Ergebnis und legt es in seinem eigenen Ordner ab. Kein Modell wird geladen.',
    needs: ['CUDA Toolkit 13 (nvcc), CMake ab 3.24, Ninja und ein C++-Compiler müssen auf diesem PC installiert sein.', 'Inference Brain installiert nichts davon.'],
    built: 'Inference Brain lädt den Quellcode der Engine herunter und baut ihn auf diesem PC.',
    panelIntro: 'Edge0 ist nicht installiert. Inference Brain installiert die getestete Version: Es lädt den Quellcode herunter, baut ihn auf diesem PC, prüft das Ergebnis und legt es in seinem eigenen Ordner ab. Kein Modell wird geladen.',
    downloads: 'Es lädt sie herunter, prüft sie',
    from: 'codeload.github.com, github.com',
    contacts: 'Verbindet sich mit codeload.github.com, github.com',
    building: 'Wird auf diesem PC gebaut',
    cancel: 'Abbrechen',
    installed: 'Edge0 0.3.0 ist installiert',
    cancelledTitle: 'Installation von Edge0 abgebrochen',
    cancelledBody: 'Es bleibt nichts erhalten. Ein neuer Versuch lädt den Quellcode erneut herunter und baut von vorn.',
    failedTitle: 'Edge0 ließ sich nicht installieren',
    logs: 'Logs öffnen',
    gone: 'Lässt sich nicht automatisch installieren',
  },
} as const;

/** The five reasons a build stops, with the daemon's `result` and the sentence the window says. */
const FAULTS = {
  build_tools_missing: {
    result: { error_code: 'build_tools_missing', wanted: 'nvcc, ninja' },
    en: 'Building this engine needs tools that are missing on this PC: nvcc, ninja. Install them with the system’s package manager and try again.',
    de: 'Zum Bauen dieser Engine fehlen auf diesem PC Werkzeuge: nvcc, ninja. Über die Paketverwaltung des Systems installieren und es erneut versuchen.',
  },
  build_tool_old: {
    result: { error_code: 'build_tool_old', found: 'CMake 3.22.1', wanted: '3.24' },
    en: 'CMake 3.22.1 is too old to build this engine. Version 3.24 or newer is needed. Update it and try again.',
    de: 'CMake 3.22.1 ist zu alt, um diese Engine zu bauen. Nötig ist Version 3.24 oder neuer. Aktualisieren und es erneut versuchen.',
  },
  build_compiler_refused: {
    result: { error_code: 'build_compiler_refused', found: '13.2.51', wanted: '13.2.86' },
    en: 'The CUDA compiler nvcc 13.2.51 on this PC produces faulty code for RTX 50 series cards. Update the CUDA Toolkit to one whose nvcc is 13.2.86 or newer and try again.',
    de: 'Der CUDA-Compiler nvcc 13.2.51 auf diesem PC erzeugt für Karten der RTX-50-Serie fehlerhaften Code. Das CUDA Toolkit auf eine Version aktualisieren, deren nvcc 13.2.86 oder neuer ist, und es erneut versuchen.',
  },
  build_libraries_missing: {
    result: { error_code: 'build_libraries_missing', wanted: 'hwloc, liburing' },
    en: 'Building this engine needs development libraries that are missing on this PC: hwloc, liburing. Install them with the system’s package manager and try again.',
    de: 'Zum Bauen dieser Engine fehlen auf diesem PC Entwicklungsbibliotheken: hwloc, liburing. Über die Paketverwaltung des Systems installieren und es erneut versuchen.',
  },
  build_failed: {
    result: { error_code: 'build_failed' },
    en: 'Building the engine failed. Details are in the logs.',
    de: 'Das Bauen der Engine ist fehlgeschlagen. Details stehen in den Logs.',
  },
} as const;

/** What the daemon's own English says; the window must not show it when it has words of its own. */
const RAW = 'cmake: command not found';

const row = (page: Page): Locator => page.locator('[data-row="missing:edge0"]');
const dialog = (page: Page): Locator => page.getByRole('dialog');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
/** The side panel of the chosen row. */
const panel = (page: Page): Locator => page.locator('[aria-labelledby="engine-card-title"]');

async function open(page: Page, lang: Lang): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=empty&lang=${lang}&theme=dark#/engines`);
  await ready(page);
  await expect(row(page)).toBeVisible();
}

async function openPlan(page: Page, lang: Lang): Promise<void> {
  await row(page).getByRole('button', { name: WORDS[lang].install, exact: true }).click();
  await expect(dialog(page)).toBeVisible();
  await expect(dialog(page)).toContainText(WORDS[lang].title);
}

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test(`the panel of a missing Edge0 offers the install in ${lang}, and says what the PC needs`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, lang);
    await expect(row(page).getByRole('button', { name: words.install, exact: true })).toBeVisible();
    await expect(row(page)).not.toContainText(words.gone);
    await row(page).getByRole('button').first().click();
    await expect(page.getByRole('heading', { name: words.setUp, level: 2 })).toBeVisible();
    await expect(panel(page).getByRole('button', { name: words.installNow })).toBeVisible();
    await expect(panel(page).getByRole('button', { name: words.adopt })).toBeVisible();
    for (const sentence of words.needs) await expect(panel(page)).toContainText(sentence);
    await expect(panel(page)).toContainText(words.built);
    // The intro says that the engine is built here, not that it is downloaded.
    await expect(panel(page)).toContainText(words.panelIntro);
    await expect(panel(page)).not.toContainText(words.downloads);
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shotPath('linux-src', 'engines', `panel-${lang}`) });
    await page.screenshot({ path: shotPath('linux-src', 'panel', `intro-${lang}`) });
    expect(seen.problems).toEqual([]);
  });

  test(`the plan of a build says it comes down, is built here and what it needs in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, lang);
    await openPlan(page, lang);
    await expect(dialog(page)).toContainText(words.intro);
    await expect(dialog(page)).toContainText(words.from);
    await expect(dialog(page)).toContainText(words.contacts);
    for (const sentence of words.needs) await expect(dialog(page)).toContainText(sentence);
    // 38.5 + 37.5 + 100.1 MB: the sum of the three parts, not the size of the first.
    await expect(dialog(page)).toContainText(/162\.6|162,6/);
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shotPath('linux-src', 'engines', `plan-${lang}`) });
    expect(seen.problems).toEqual([]);
  });

  test(`the build has a stage of its own in ${lang}: the words, no percent, no bar, and a way out`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, lang);
    await openPlan(page, lang);
    await dialog(page).getByRole('button', { name: words.install, exact: true }).click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await calls(page)).toContain('dispatch install_runtime');

    await row(page).getByRole('button').first().click();
    await expect(row(page)).toContainText(words.building, { timeout: 20_000 });
    await expect(row(page).getByRole('progressbar')).toHaveCount(0);
    await expect(row(page)).not.toContainText('%');
    await expect(panel(page)).toContainText(words.building);
    await expect(panel(page).getByRole('progressbar')).toHaveCount(0);
    await expect(panel(page).getByRole('button', { name: words.cancel })).toBeVisible();
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('linux-src', 'engines', `building-${lang}`) });

    // The build ends with the engine in the list, as every install does.
    await expect(toasts(page)).toContainText(words.installed, { timeout: 15_000 });
    await expect(page.locator('[data-row="edge0-0.3.0"]')).toBeVisible();
    expect(seen.problems).toEqual([]);
  });

  test(`a cancelled build says that nothing was kept, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, lang);
    await openPlan(page, lang);
    await dialog(page).getByRole('button', { name: words.install, exact: true }).click();
    await row(page).getByRole('button').first().click();
    await expect(panel(page)).toContainText(words.building, { timeout: 20_000 });
    await panel(page).getByRole('button', { name: words.cancel }).click();
    await expect(toasts(page)).toContainText(words.cancelledTitle);
    await expect(toasts(page)).toContainText(words.cancelledBody);
    expect(await toasts(page).innerText()).not.toMatch(/continues|setzt dort fort|kept\. A new try continues/);
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('linux-src', 'engines', `cancelled-${lang}`) });
    expect(seen.problems).toEqual([]);
  });

  test(`a PC without a tool is refused in words that name it, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, lang);
    await openPlan(page, lang);
    await refuseNext(page, RAW, 'job', undefined, FAULTS.build_tools_missing.result);
    await dialog(page).getByRole('button', { name: words.install, exact: true }).click();
    await expect(toasts(page)).toContainText(words.failedTitle);
    await expect(toasts(page)).toContainText(FAULTS.build_tools_missing[lang]);
    expect(await toasts(page).innerText()).not.toContain(RAW);
    expect(await toasts(page).innerText()).not.toMatch(/[{}]|exit status|\/tmp|staging|\.log\b/);
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('linux-src', 'engines', `refused-${lang}`) });
    await toasts(page).getByRole('button', { name: words.logs }).click();
    await expect.poll(() => calls(page)).toContain('shell.openLogs');
    expect(seen.problems).toEqual([]);
  });

  for (const code of ['build_tool_old', 'build_compiler_refused', 'build_libraries_missing', 'build_failed'] as const) {
    test(`a build that stops for ${code} says it in ${lang}, with the values filled`, async ({ page }) => {
      await open(page, lang);
      await openPlan(page, lang);
      await refuseNext(page, RAW, 'job', undefined, FAULTS[code].result);
      await dialog(page).getByRole('button', { name: words.install, exact: true }).click();
      await expect(toasts(page)).toContainText(FAULTS[code][lang]);
      expect(await toasts(page).innerText()).not.toContain(RAW);
      expect(await toasts(page).innerText()).not.toMatch(/[{}]/);
    });
  }
}
