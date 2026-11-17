import { resolve } from 'node:path';

import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath } from './helpers.ts';

// A repository that is one released model folder (Edge0's) on the Hugging Face tab. The search lists the
// folder as what it is (its size, no "Images" tag, no bar, a verdict that says whether it is measured), and
// the open page has ONE button that downloads and sets up the folder, with what it will do stated above it:
// the size in files, where it comes from, the fit, the engine, how every file is checked, the disk. The press
// runs the setup's own chain (plan, engine, download, checking, adding, start) as its progress card, ends in
// "added to your models", and every refusal of the plan is worded. The fixture hub (`fixtureHuggingFace.ts`)
// has the four released folders and an ordinary GGUF repository of the same maker whose long quant name used
// to push the verdict out of its line; `?hffolder=` scripts its listing and its refusals, `?hf=hold` stops the
// download at its half. Screenshots go to target/desktop-shots/huggingface/ (huggingface-edge0-<state>-<lang>.png),
// or to IB_HF_SHOTS when it is set, at the width of the owner's dialog (700 px).

type Lang = 'en' | 'de';

const Q3K = 'Edge0-145B-q3k';
const NVFP4 = 'Edge0-145B-NVFP4';
const PREVIEW = 'Edge0-35B-A3B-preview-GGUF';
/** The width the owner's screenshots of the dialog have. */
const NARROW = { width: 700, height: 1000 } as const;
/** Where the fixture's Windows PC keeps the folder: a drive path, as the daemon states it. */
const WINDOWS_FOLDER = 'C:\\Users\\user\\AppData\\Local\\InferenceBrain\\models\\Edge0\\Edge0-145B-NVFP4';

const WORDS = {
  en: {
    results: 'Search results',
    tag: 'Edge0 folder',
    images: 'Images',
    licence: 'The licence the author states on the model page: other: edge0-community-model-1.0',
    fits: 'Folder fits this PC',
    likely: 'Likely fits this PC',
    unlikely: 'Likely does not fit this PC',
    unknown: 'Fit not known',
    fileFits: 'File fits the graphics card',
    size68: /^98\.1.GB in 68 files$/,
    size20: /^105.GB in 20 files$/,
    back: 'Back to results',
    folder: 'Model folder',
    versions: 'Version (quant)',
    from: (repo: string) => `From huggingface.co/Edge0/${repo}.`,
    checked: /^Every file is checked against what Hugging Face states for it \(commit [0-9a-f]{7}\)\.$/,
    engineBuild: 'Edge0 is not installed yet and is set up first (on Linux it is built from source, a few minutes).',
    engineDownload: /^Edge0 is not installed yet and is set up first \(30\.0.MB to download\)\.$/,
    built: /built from source|Linux|minutes/,
    what: (files: number) => `Downloads the ${String(files)} files of the folder into your models folder, checks each one, sets up the Edge0 engine if it is missing, adds the model and starts it.`,
    estimated: /Worked out from the folder’s file sizes by the rule of the memory check at the start, with the engine’s own memory as measured for the shipped model \(context 131,072 tokens\)\. Not measured on this PC\.$/,
    button: (size: string) => new RegExp(`^Download and set up \\(${size}\\)$`),
    buttonHere: 'Set up',
    anyway: 'Download it anyway',
    plan: 'Reading the folder’s file list …',
    cancel: 'Cancel download',
    cancelledTitle: 'Download cancelled',
    cancelledBody: 'The file that was being downloaded was deleted. Files that are whole stay in the models folder, and a new start continues from them.',
    cancelNote: 'Cancelling deletes the file that is being downloaded. Files that are whole stay in the models folder, and a new start continues from them.',
    downloading: /^Downloading · .* of .* · \d+%$/,
    building: 'Building the engine on this PC',
    added: 'Edge0-145B-NVFP4 is added to your models.',
    done: 'Done',
    another: 'Back to results',
    failedTitle: 'The folder was not set up',
    failedPart: 'The model could not be downloaded. Details are in the logs.',
    notStarted: 'Not started: another model is running',
    noCommit: 'Hugging Face names no commit for this repository, so its files cannot be checked.',
    incomplete: 'The folder lacks latent_dense_q8.bin, which Edge0 needs.',
    noRoom: /^Not enough disk space: 105.GB still to download, 37\.3.GB free\.$/,
    refusals: {
      moved: 'The repository changed on Hugging Face since it was listed. Search again, then start the download.',
      'unknown-model': 'Edge0 as this app sets it up does not run this model (edge0-999b-fp4). Nothing was downloaded.',
      unverifiable: 'tokenizer.model cannot be checked: Hugging Face publishes no SHA-256 for it. Nothing was downloaded.',
      mismatch: 'model.json did not arrive as Hugging Face lists it. Nothing was written. A damaged download or a file that changed on Hugging Face can cause this; try again later.',
      'unsafe-name': 'Index.TXT cannot be written: its name is not one this app can write as a file, or another file of the folder has the same name in other letters. Nothing was downloaded.',
      'path-too-long': 'A file of the folder would have a path of 281 characters, and Windows opens at most 259. Put the models folder higher in the filesystem, then start again. Nothing was downloaded.',
    },
    idleTitle: 'Nothing searched yet',
    idleBody: 'Results appear here, each with the version that fits this PC.',
    cancelledSetup: 'Setup cancelled',
    cancelledPlan: 'Nothing was downloaded.',
    anotherSetup: 'Another setup is running.',
  },
  de: {
    results: 'Suchergebnisse',
    tag: 'Edge0-Ordner',
    images: 'Bilder',
    licence: 'Die Lizenz, die der Autor auf der Modellseite nennt: other: edge0-community-model-1.0',
    fits: 'Ordner passt auf diesen PC',
    likely: 'Passt voraussichtlich auf diesen PC',
    unlikely: 'Passt voraussichtlich nicht auf diesen PC',
    unknown: 'Passform unbekannt',
    fileFits: 'Datei passt auf die Grafikkarte',
    size68: /^98,1.GB in 68 Dateien$/,
    size20: /^105.GB in 20 Dateien$/,
    back: 'Zurück zu den Treffern',
    folder: 'Modellordner',
    versions: 'Version (Quant)',
    from: (repo: string) => `Von huggingface.co/Edge0/${repo}.`,
    checked: /^Jede Datei wird gegen die Angaben von Hugging Face geprüft \(Commit [0-9a-f]{7}\)\.$/,
    engineBuild: 'Edge0 ist noch nicht installiert und wird zuerst eingerichtet (unter Linux aus dem Quelltext gebaut, einige Minuten).',
    engineDownload: /^Edge0 ist noch nicht installiert und wird zuerst eingerichtet \(30,0.MB werden heruntergeladen\)\.$/,
    built: /Quelltext|Linux|Minuten/,
    what: (files: number) => `Lädt die ${String(files)} Dateien des Ordners in Ihren Modellordner, prüft jede einzelne, richtet die Engine Edge0 ein, falls sie fehlt, fügt das Modell hinzu und startet es.`,
    estimated: /Berechnet aus den Dateigrößen des Ordners nach der Regel der Speicherprüfung beim Start, mit dem eigenen Speicherbedarf der Engine, wie er für das mitgelieferte Modell gemessen wurde \(Kontext 131\.072 Token\)\. Auf diesem PC nicht gemessen\.$/,
    button: (size: string) => new RegExp(`^Herunterladen und einrichten \\(${size}\\)$`),
    buttonHere: 'Einrichten',
    anyway: 'Trotzdem herunterladen',
    plan: 'Dateiliste des Ordners wird gelesen …',
    cancel: 'Download abbrechen',
    cancelledTitle: 'Download abgebrochen',
    cancelledBody: 'Die Datei, die gerade heruntergeladen wurde, wurde gelöscht. Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.',
    cancelNote: 'Beim Abbrechen wird die Datei gelöscht, die gerade heruntergeladen wird. Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.',
    downloading: /^Wird heruntergeladen · .* von .* · \d+\s?%$/,
    building: 'Engine wird auf diesem PC gebaut',
    added: 'Edge0-145B-NVFP4 ist zu den Modellen hinzugefügt.',
    done: 'Fertig',
    another: 'Zurück zu den Treffern',
    failedTitle: 'Der Ordner wurde nicht eingerichtet',
    failedPart: 'Das Modell ließ sich nicht herunterladen. Details stehen in den Logs.',
    notStarted: 'Nicht gestartet: Ein anderes Modell läuft',
    noCommit: 'Hugging Face nennt für dieses Repository keinen Commit, daher lassen sich die Dateien nicht prüfen.',
    incomplete: 'Im Ordner fehlt latent_dense_q8.bin; Edge0 braucht diese Datei.',
    noRoom: /^Nicht genug Speicherplatz: 105.GB sind noch herunterzuladen, 37,3.GB sind frei\.$/,
    refusals: {
      moved: 'Das Repository hat sich auf Hugging Face geändert, seit es aufgelistet wurde. Suchen Sie erneut und starten Sie den Download dann noch einmal.',
      'unknown-model': 'Edge0 kann in der Version, die diese App einrichtet, dieses Modell nicht ausführen (edge0-999b-fp4). Es wurde nichts heruntergeladen.',
      unverifiable: 'tokenizer.model lässt sich nicht prüfen: Hugging Face veröffentlicht dafür keine SHA-256-Prüfsumme. Es wurde nichts heruntergeladen.',
      mismatch: 'model.json ist nicht so angekommen, wie Hugging Face die Datei auflistet. Es wurde nichts geschrieben. Ursache kann ein beschädigter Download oder eine geänderte Datei sein; versuchen Sie es später erneut.',
      'unsafe-name': 'Index.TXT lässt sich nicht schreiben: Der Name ist keiner, den diese App als Datei schreiben kann, oder eine andere Datei des Ordners heißt gleich, nur in anderer Groß- und Kleinschreibung. Es wurde nichts heruntergeladen.',
      'path-too-long': 'Eine Datei des Ordners hätte einen Pfad von 281 Zeichen, und Windows öffnet höchstens 259. Legen Sie den Modellordner weiter oben im Dateisystem ab und starten Sie dann erneut. Es wurde nichts heruntergeladen.',
    },
    idleTitle: 'Noch nichts gesucht',
    idleBody: 'Die Treffer erscheinen hier, jeder mit der Version, die zu diesem PC passt.',
    cancelledSetup: 'Einrichtung abgebrochen',
    cancelledPlan: 'Es wurde nichts heruntergeladen.',
    anotherSetup: 'Eine andere Einrichtung läuft.',
  },
} as const;

async function openHub(page: Page, lang: Lang, scripts = 'hf=fast'): Promise<Locator> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&lang=${lang}&theme=dark&${scripts}#/models`);
  await ready(page);
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
  const panel = page.getByRole('dialog');
  await expect(panel).toBeVisible();
  await panel.getByRole('tab').last().click();
  await expect(panel.getByRole('search')).toBeVisible();
  return panel;
}

async function search(panel: Locator, lang: Lang): Promise<Locator> {
  await panel.getByRole('searchbox').fill('edge0');
  await panel.getByRole('searchbox').press('Enter');
  const list = panel.getByRole('region', { name: WORDS[lang].results });
  await expect(list).toBeVisible();
  return list;
}

/** Opens `name` from the results. */
async function openFolder(panel: Locator, lang: Lang, name: string): Promise<void> {
  const list = await search(panel, lang);
  await list.getByRole('button', { name, exact: true }).click();
  await expect(panel.getByRole('heading', { level: 3, name })).toBeVisible();
}

/**
 * Closes the panel, leaves Models for another screen and comes back to it, and opens the panel again: a panel that is
 * new (the one that was closed is gone with its screen), which finds a setup that runs by the job the daemon lists.
 */
async function leaveAndComeBack(page: Page, panel: Locator): Promise<void> {
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await page.evaluate(() => {
    location.hash = '#/engines';
  });
  await expect(page.getByRole('main').getByRole('heading', { level: 1 })).not.toHaveText(/^(Models|Modelle)$/);
  await page.evaluate(() => {
    location.hash = '#/models';
  });
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
}

async function shot(page: Page, name: string, lang: Lang | 'xx'): Promise<void> {
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page), name).toEqual([]);
  const directory = process.env.IB_HF_SHOTS;
  const path = directory === undefined ? shotPath('huggingface', 'huggingface', `edge0-${name}-${lang}`) : resolve(directory, `huggingface-edge0-${name}-${lang}.png`);
  await page.screenshot({ path });
}

/** The folder page's one button. */
const pressable = (panel: Locator, lang: Lang): Locator => panel.getByRole('button', { name: lang === 'en' ? /^Download and set up|^Set up$/ : /^Herunterladen und einrichten|^Einrichten$/ });

/** Nothing of the panel's text is cut off at its side: no element is wider than the panel's body. */
async function nothingClipped(panel: Locator): Promise<void> {
  const clipped = await panel.evaluate((root) => {
    const body = root.querySelector('[role="group"]');
    if (body === null) return ['no panel body'];
    const width = body.getBoundingClientRect().right;
    return [...body.querySelectorAll('*')]
      .filter((element) => element.closest('.sr-only') === null)
      // the pinned action row spans the sheet's whole width on purpose (its content, inside its padding, is checked)
      .filter((element) => getComputedStyle(element).position !== 'sticky')
      .filter((element) => element.getBoundingClientRect().right > width + 1 || (element.scrollWidth > element.clientWidth + 1 && getComputedStyle(element).overflowX !== 'visible' && getComputedStyle(element).textOverflow !== 'ellipsis'))
      .map((element) => `${element.tagName} ${element.textContent.slice(0, 40)}`);
  });
  expect(clipped).toEqual([]);
}

// The pseudo-locale makes every sentence at least 40 % longer: nothing of the folder's page, of its
// progress or of its refusals may be cut off at the width of the dialog.
test('the_folder_page_and_its_run_fit_the_dialog_in_the_pseudo_locale', async ({ page }) => {
  await page.setViewportSize(NARROW);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto('/?scenario=ready&lang=xx&theme=dark&hf=hold#/models');
  await ready(page);
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
  const panel = page.getByRole('dialog');
  await panel.getByRole('tab').last().click();
  await panel.getByRole('searchbox').fill('edge0');
  await panel.getByRole('searchbox').press('Enter');
  await panel.getByRole('button', { name: NVFP4, exact: true }).click();
  await expect(panel.getByRole('heading', { level: 3, name: NVFP4 })).toBeVisible();
  await nothingClipped(panel);
  await shot(page, 'folder-page', 'xx');
  await panel.locator('button.bg-primary').click();
  await expect(panel.locator('[data-part="model"][data-state="running"]')).toBeVisible();
  await nothingClipped(panel);
  await shot(page, 'folder-running', 'xx');
});

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test.describe(`the Edge0 folders on the Hugging Face tab (${lang})`, () => {
    test('a_folder_is_listed_as_the_folder_with_its_size_and_nothing_of_a_quant', async ({ page }) => {
      // Tall enough for the whole list, the ordinary GGUF repository below the folders included.
      await page.setViewportSize({ width: 1440, height: 1100 });
      const panel = await openHub(page, lang);
      const list = await search(panel, lang);
      const rows = list.getByRole('listitem');
      await expect(rows).toHaveCount(5);
      for (const name of [Q3K, NVFP4, 'Edge0-120B-q3k', 'Edge0-120B-NVFP4']) {
        const row = rows.filter({ has: page.getByRole('button', { name, exact: true }) });
        await expect(row.getByText(words.tag, { exact: true })).toBeVisible();
        // The folder holds the picture reader, so the tag of a model that reads images (`vision` of the listing); nothing of a
        // file: no fit bar, no GGUF name, no verdict from a file's size.
        await expect(row.getByText(words.images, { exact: true })).toHaveCount(1);
        await expect(row.getByRole('img')).toHaveCount(0);
        await expect(row).not.toContainText('model-skeleton');
        await expect(row).not.toContainText(words.fileFits);
      }
      // The size is the whole folder's: the setup entry's 98.1 GB in 68 files, and 20 files for NVFP4.
      const q3k = rows.filter({ has: page.getByRole('button', { name: Q3K, exact: true }) });
      const nvfp4 = rows.filter({ has: page.getByRole('button', { name: NVFP4, exact: true }) });
      await expect(q3k.getByText(words.size68)).toBeVisible();
      await expect(nvfp4.getByText(words.size20)).toBeVisible();
      // The verdict is the shipped entry's own (measured) where an entry sets the folder up, and the
      // library's estimate from the listing's sizes anywhere else: no more "Fit not known" for it.
      await expect(q3k.getByText(words.fits, { exact: true })).toBeVisible();
      await expect(nvfp4.getByText(words.likely, { exact: true })).toBeVisible();
      await expect(nvfp4.getByText(words.unknown, { exact: true })).toHaveCount(0);
      // The licence tag is cut with an ellipsis; its tip says all of it.
      await expect(q3k.locator('[title]', { hasText: 'edge0-community' }).first()).toHaveAttribute('title', words.licence);
      await shot(page, 'list', lang);
    });

    test('the_verdict_of_a_long_quant_name_keeps_its_words', async ({ page }) => {
      await page.setViewportSize({ width: 1440, height: 1100 });
      const panel = await openHub(page, lang);
      const list = await search(panel, lang);
      const row = list.getByRole('listitem').filter({ has: page.getByRole('button', { name: PREVIEW, exact: true }) });
      const verdict = row.getByText(words.fileFits, { exact: true });
      await expect(verdict).toBeVisible();
      // The long file name is what gives way (an ellipsis), not the words beside it.
      const box = await verdict.boundingBox();
      expect(box?.height ?? 0).toBeLessThan(24);
      const quant = row.locator('span.truncate', { hasText: 'Edge0-35B-A3B-preview-lossless' });
      await expect(quant).toBeVisible();
      expect(await quant.evaluate((element) => element.scrollWidth <= element.clientWidth + 1 || getComputedStyle(element).textOverflow === 'ellipsis')).toBe(true);
      // The size after it is whole, and inside the row.
      const size = row.getByText(lang === 'en' ? /· 18\.2.GB$/ : /· 18,2.GB$/);
      await expect(size).toBeVisible();
      const [sizeBox, rowBox] = [await size.boundingBox(), await row.boundingBox()];
      expect((sizeBox?.x ?? 0) + (sizeBox?.width ?? 0)).toBeLessThanOrEqual((rowBox?.x ?? 0) + (rowBox?.width ?? 0));
    });

    test('an_open_folder_says_what_its_one_button_does_above_it', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang);
      await openFolder(panel, lang, Q3K);
      await expect(panel.getByRole('heading', { level: 4, name: words.folder })).toBeVisible();
      await expect(panel.getByText(words.size68)).toBeVisible();
      // where it comes from, the measured verdict, the engine, how every file is checked, what the button does
      await expect(panel.getByText(words.from(Q3K))).toBeVisible();
      await expect(panel.getByText(words.fits, { exact: true })).toBeVisible();
      await expect(panel.getByText(words.estimated)).toHaveCount(0);
      await expect(panel.getByText(words.engineBuild, { exact: true })).toBeVisible();
      await expect(panel.getByText(words.checked)).toBeVisible();
      await expect(panel.getByText(words.what(68), { exact: true })).toBeVisible();
      // ONE primary button, on, with the size it will download; no version to pick, no box to confirm
      const button = pressable(panel, lang);
      await expect(button).toHaveCount(1);
      await expect(button).toBeEnabled();
      await expect(button).toHaveText(words.button('98[.,]1.GB'));
      await expect(panel.getByText(words.versions)).toHaveCount(0);
      await expect(panel.getByRole('radio')).toHaveCount(0);
      await expect(panel.getByRole('checkbox')).toHaveCount(0);
      // The open folder carries the tag of a model that reads images in its header (the folder holds the picture reader).
      await expect(panel.getByText(words.images, { exact: true })).toHaveCount(1);
      // the statement is above the button
      const [what, press] = [await panel.getByText(words.what(68), { exact: true }).boundingBox(), await button.boundingBox()];
      expect((what?.y ?? 1e9) + (what?.height ?? 0)).toBeLessThanOrEqual(press?.y ?? 0);
      await nothingClipped(panel);
      await shot(page, 'folder-page', lang);

      // A folder no entry sets up has the same page, with the estimate in place of the measurement.
      await panel.getByRole('button', { name: words.back }).click();
      await panel.getByRole('button', { name: NVFP4, exact: true }).click();
      await expect(panel.getByText(words.likely, { exact: true })).toBeVisible();
      await expect(panel.getByText(words.estimated)).toBeVisible();
      await expect(panel.getByText(words.size20)).toBeVisible();
      await expect(pressable(panel, lang)).toHaveText(words.button('105.GB'));
      await expect(pressable(panel, lang)).toBeEnabled();
      await nothingClipped(panel);
      await shot(page, 'folder-page-estimated', lang);
    });

    test('on_windows_the_engine_is_a_download_and_nothing_says_it_is_built', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang, 'hf=fast&platform=windows');
      await openFolder(panel, lang, NVFP4);
      // the engine's install plan is a download of a verified archive: its size, no build, no Linux
      await expect(panel.getByText(words.engineDownload)).toBeVisible();
      await expect(panel.getByText(words.built)).toHaveCount(0);
      await expect(pressable(panel, lang)).toBeEnabled();
      await nothingClipped(panel);
      await shot(page, 'folder-page-windows', lang);
      // the run is the same chain, and ends added
      await pressable(panel, lang).click();
      await expect(panel.getByText(words.added)).toBeVisible({ timeout: 15_000 });
      await expect(panel.getByText(words.built)).toHaveCount(0);
      await shot(page, 'folder-done-windows', lang);
      // the model's page names the folder by its last component of a drive path (backslashes), not the whole path
      await panel.getByRole('button', { name: words.done }).click();
      const file = page.getByRole('region', { name: lang === 'en' ? 'File' : 'Datei' });
      await expect(file).toContainText(NVFP4);
      await expect(file).not.toContainText('Users');
    });

    test('on_windows_a_failure_that_names_a_path_shows_it_as_the_daemon_wrote_it', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang, 'hf=fast&platform=windows&hffolder=fail-download');
      await openFolder(panel, lang, NVFP4);
      await pressable(panel, lang).click();
      await expect(panel.locator('[data-part="model"]').getByText(`${WINDOWS_FOLDER}\\experts.bin: Access is denied. (os error 5)`)).toBeVisible();
      await nothingClipped(panel);
      await shot(page, 'folder-failed-windows', lang);
    });

    test('the_press_runs_the_whole_setup_and_ends_with_the_model_added', async ({ page }) => {
      await page.setViewportSize(NARROW);
      // The default pace: the plan line, the engine built on this PC, the download in steps, the checking.
      const panel = await openHub(page, lang, 'hf=slow');
      await openFolder(panel, lang, NVFP4);
      await pressable(panel, lang).click();
      await expect(panel.getByText(words.plan)).toBeVisible();
      await expect(panel.getByRole('button', { name: words.cancel })).toBeVisible();
      const card = panel.getByLabel(lang === 'en' ? 'Progress of the setup' : 'Fortschritt der Einrichtung');
      await expect(card).toBeVisible();
      await expect(card.getByText(words.building)).toBeVisible();
      await expect(card.getByText(words.downloading)).toBeVisible({ timeout: 15_000 });
      await expect(panel.getByText(words.cancelNote)).toBeVisible();
      await nothingClipped(panel);
      await shot(page, 'folder-running', lang);
      // the end is the one a single file has
      await expect(panel.getByText(words.added)).toBeVisible({ timeout: 25_000 });
      await expect(panel.getByRole('button', { name: words.done })).toBeVisible();
      await expect(panel.getByRole('button', { name: words.another })).toBeVisible();
      await expect(card.locator('[data-part][data-state="done"]')).toHaveCount(3);
      await nothingClipped(panel);
      await shot(page, 'folder-done', lang);
      // "Done" leaves the panel for the model's page, where Start and Load are
      await panel.getByRole('button', { name: words.done }).click();
      await expect(page).toHaveURL(/#\/models\/edge0-145b-nvfp4/);
    });

    test('the_download_can_be_cancelled_and_says_what_stays', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang, 'hf=hold');
      await openFolder(panel, lang, NVFP4);
      await pressable(panel, lang).click();
      const card = panel.getByLabel(lang === 'en' ? 'Progress of the setup' : 'Fortschritt der Einrichtung');
      await expect(card.getByText(words.downloading)).toBeVisible();
      await shot(page, 'folder-halfway', lang);
      await panel.getByRole('button', { name: words.cancel }).click();
      await expect(panel.getByText(words.cancelledTitle)).toBeVisible();
      await expect(panel.getByText(words.cancelledBody)).toBeVisible();
      await expect(panel.getByRole('button', { name: words.cancel })).toHaveCount(0);
      await nothingClipped(panel);
      await shot(page, 'folder-cancelled', lang);
      // back on the folder's page, which can start it again
      await panel.getByRole('button', { name: lang === 'en' ? 'Back' : 'Zurück', exact: true }).click();
      await expect(pressable(panel, lang)).toBeEnabled();
    });

    for (const [mode, sentence] of Object.entries(words.refusals)) {
      test(`the_refusal_of_the_plan_is_worded_${mode}`, async ({ page }) => {
        await page.setViewportSize(NARROW);
        const panel = await openHub(page, lang, `hf=fast&hffolder=${mode}`);
        await openFolder(panel, lang, NVFP4);
        await pressable(panel, lang).click();
        // the plan refuses before any part of the chain has begun: no card, nothing downloaded
        await expect(panel.getByText(words.failedTitle)).toBeVisible();
        await expect(panel.getByText(sentence, { exact: true })).toBeVisible();
        await expect(panel.locator('[data-part]')).toHaveCount(0);
        await nothingClipped(panel);
        if (mode === 'mismatch') await shot(page, 'folder-refused', lang);
        await panel.getByRole('button', { name: lang === 'en' ? 'Back' : 'Zurück', exact: true }).click();
        await expect(pressable(panel, lang)).toBeVisible();
      });
    }

    test('too_little_room_is_refused_before_the_press_and_again_by_the_plan', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang, 'hf=fast&hffolder=disk-short');
      await openFolder(panel, lang, NVFP4);
      await expect(panel.getByText(words.noRoom)).toBeVisible();
      await expect(pressable(panel, lang)).toBeDisabled();
      await nothingClipped(panel);
      await shot(page, 'folder-no-room', lang);
      // the same words when the plan refuses (a disk that filled between the listing and the press)
      const again = await openHub(page, lang, 'hf=fast&hffolder=no-room');
      await openFolder(again, lang, NVFP4);
      await pressable(again, lang).click();
      await expect(again.getByText(words.noRoom)).toBeVisible();
    });

    test('a_folder_the_hub_names_no_commit_for_or_that_lacks_a_file_cannot_be_pressed', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const none = await openHub(page, lang, 'hf=fast&hffolder=no-commit');
      await openFolder(none, lang, NVFP4);
      await expect(none.getByText(words.noCommit)).toBeVisible();
      await expect(pressable(none, lang)).toBeDisabled();
      const lacking = await openHub(page, lang, 'hf=fast&hffolder=incomplete');
      await openFolder(lacking, lang, NVFP4);
      await expect(lacking.getByText(words.incomplete)).toBeVisible();
      await expect(pressable(lacking, lang)).toBeDisabled();
    });

    test('a_folder_that_likely_does_not_fit_starts_only_on_the_word_download_it_anyway', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang, 'hf=fast&hffolder=no-fit');
      await openFolder(panel, lang, NVFP4);
      await expect(panel.getByText(words.unlikely, { exact: true })).toBeVisible();
      await expect(pressable(panel, lang)).toBeDisabled();
      await panel.getByRole('checkbox', { name: words.anyway }).click();
      await expect(pressable(panel, lang)).toBeEnabled();
      await nothingClipped(panel);
      await shot(page, 'folder-page-no-fit', lang);
    });

    test('files_that_are_here_are_not_downloaded_again', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const partly = await openHub(page, lang, 'hf=fast&hffolder=partly');
      await openFolder(partly, lang, NVFP4);
      await expect(pressable(partly, lang)).toHaveText(words.button('44[.,]3.GB'));
      const wholly = await openHub(page, lang, 'hf=fast&hffolder=here');
      await openFolder(wholly, lang, NVFP4);
      await expect(pressable(wholly, lang)).toHaveText(words.buttonHere);
      await pressable(wholly, lang).click();
      await expect(wholly.getByText(words.added)).toBeVisible();
    });

    test('the_empty_state_of_the_tab_has_its_title_above_its_body', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang);
      const title = panel.getByText(words.idleTitle, { exact: true });
      const body = panel.getByText(words.idleBody, { exact: true });
      await expect(title).toBeVisible();
      const [above, below] = [await title.boundingBox(), await body.boundingBox()];
      // two lines, not one run together: the body starts under the title's last line
      expect(below?.y ?? 0).toBeGreaterThanOrEqual((above?.y ?? 1e9) + (above?.height ?? 0) - 1);
      await shot(page, 'empty-state', lang);
    });

    // The owner's window: 1280 x 800, where the dialog is 736 px tall and the folder's facts are longer than it is.
    for (const size of [{ width: 1280, height: 800 }, { width: 700, height: 800 }]) {
      test(`the_button_of_a_folder_is_in_view_at_the_default_height_of_the_dialog_${String(size.width)}`, async ({ page }) => {
        await page.setViewportSize(size);
        const panel = await openHub(page, lang);
        await openFolder(panel, lang, NVFP4);
        const button = pressable(panel, lang);
        await expect(button).toBeVisible();
        const [box, dialog, footer] = [await button.boundingBox(), await panel.boundingBox(), await panel.getByRole('button', { name: lang === 'en' ? 'Close' : 'Schließen', exact: true }).last().boundingBox()];
        // inside the dialog, above its footer, with no scrolling
        expect((box?.y ?? 1e9) + (box?.height ?? 0)).toBeLessThanOrEqual(footer?.y ?? 0);
        expect((box?.y ?? 1e9) + (box?.height ?? 0)).toBeLessThanOrEqual((dialog?.y ?? 0) + (dialog?.height ?? 0));
        // with the sentence that says what it does
        await expect(panel.getByText(words.what(20), { exact: true })).toBeVisible();
        await shot(page, `folder-page-${String(size.width)}x${String(size.height)}`, lang);
      });
    }

    test('a_setup_that_runs_is_followed_again_when_the_panel_is_opened_again', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang, 'hf=hold');
      await openFolder(panel, lang, NVFP4);
      await pressable(panel, lang).click();
      const card = panel.getByLabel(lang === 'en' ? 'Progress of the setup' : 'Fortschritt der Einrichtung');
      await expect(card.getByText(words.downloading)).toBeVisible();
      // the panel is closed (closing does not stop the setup) and opened again on a new visit of Models
      await leaveAndComeBack(page, panel);
      const again = page.getByRole('dialog');
      await again.getByRole('tab').last().click();
      // the same setup, with its progress and its Cancel: not a page that calls it "another setup"
      await expect(again.getByLabel(lang === 'en' ? 'Progress of the setup' : 'Fortschritt der Einrichtung').getByText(words.downloading)).toBeVisible();
      await expect(again.getByRole('button', { name: words.cancel })).toBeVisible();
      await expect(again.getByText(words.anotherSetup)).toHaveCount(0);
      await shot(page, 'folder-followed-again', lang);
      await again.getByRole('button', { name: words.cancel }).click();
      await expect(again.getByText(words.cancelledTitle)).toBeVisible();
    });

    test('a_setup_in_its_plan_step_is_followed_and_its_cancel_says_nothing_was_downloaded', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const panel = await openHub(page, lang, 'hf=plan');
      await openFolder(panel, lang, NVFP4);
      await pressable(panel, lang).click();
      await expect(panel.getByText(words.plan)).toBeVisible();
      // the plan step has no progress yet: the panel closed and opened again still follows the setup
      await leaveAndComeBack(page, panel);
      const again = page.getByRole('dialog');
      await again.getByRole('tab').last().click();
      await expect(again.getByText(words.plan)).toBeVisible();
      await expect(again.getByText(words.anotherSetup)).toHaveCount(0);
      await again.getByRole('button', { name: words.cancel }).click();
      await expect(again.getByText(words.cancelledSetup)).toBeVisible();
      await expect(again.getByText(words.cancelledPlan, { exact: true })).toBeVisible();
      await expect(again.getByText(words.cancelledTitle)).toHaveCount(0);
      await expect(again.getByText(words.cancelledBody)).toHaveCount(0);
      await shot(page, 'folder-cancelled-plan', lang);
    });

    test('an_interrupted_download_is_continued_on_a_disk_that_has_room_for_the_rest', async ({ page }) => {
      await page.setViewportSize(NARROW);
      // 60 GB of the big file are staged; the disk has room for the rest and the margin, not for the whole folder
      const panel = await openHub(page, lang, 'hf=fast&hffolder=resumable');
      await openFolder(panel, lang, NVFP4);
      await expect(pressable(panel, lang)).toBeEnabled();
      await expect(pressable(panel, lang)).toHaveText(words.button('49[.,]2.GB'));
      await expect(panel.getByText(words.noRoom)).toHaveCount(0);
      await shot(page, 'folder-page-resumable', lang);
    });

    test('a_part_that_fails_is_worded_by_its_row_and_a_start_that_is_parked_is_said', async ({ page }) => {
      await page.setViewportSize(NARROW);
      const failing = await openHub(page, lang, 'hf=fast&hffolder=fail-download');
      await openFolder(failing, lang, NVFP4);
      await pressable(failing, lang).click();
      await expect(failing.getByText(words.failedTitle)).toBeVisible();
      await expect(failing.locator('[data-part="model"]').getByText(words.failedPart)).toBeVisible();
      await nothingClipped(failing);
      await shot(page, 'folder-failed', lang);
      const parked = await openHub(page, lang, 'hf=fast&hffolder=another-model');
      await openFolder(parked, lang, NVFP4);
      await pressable(parked, lang).click();
      await expect(parked.getByText(words.added)).toBeVisible();
      await expect(parked.locator('[data-part="start"]').getByText(words.notStarted)).toBeVisible();
    });
  });
}
