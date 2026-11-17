import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, sentCalls, settled, shotPath, slowCalls, watch } from './helpers.ts';

// The "Understand images (Vision)" row of the model page, in every state of its table. The fixture
// makes the scenario's model (`aster-35b-a3b`, which does not run) one of them with `?vision=`:
//   on  off  fetch  search  flag  flag-unknown  none  own  on-demand  off-demand  fetch-demand
//   on-processor  off-processor  fetch-processor  old-processor
// (the three after them have the reader Strata starts with the first picture, which holds no GPU memory otherwise;
// `on-processor`, `off-processor`, `fetch-processor` and `old-processor` are Edge0's, whose reader a helper
// program runs on the processor, with `?engine=edge0`; `old-processor` is an install without that helper)
// and `?visionrefusal=no_projector_found|vision_encoder_missing|failed|error|cancelled` makes the switch end in a refusal,
// `?visionpace=hold` holds the fetch of the picture reader half way (`fixtureVision.ts`). The model
// that runs (`strata-swift-1-5-iq3-s`) has the default of its engine: images off, the reader to fetch.
// Screenshots go to target/desktop-shots/model-detail-vision/<name>.png.

const MODEL = 'aster-35b-a3b';
const RUNNING = 'strata-swift-1-5-iq3-s';
const LANGS = ['en', 'de', 'xx'] as const;
type Lang = (typeof LANGS)[number];

/** The windows the overflow specs use: a 1093 x 614 and the smallest 800 x 520 window at Large, and 800 x 520 itself. */
const WINDOWS = [
  { name: '800 x 520', width: 800, height: 520 },
  { name: '1093 x 614 at Large', width: 874, height: 491 },
  { name: '800 x 520 at Large', width: 640, height: 416 },
] as const;

interface State {
  readonly mode: string;
  /** The switch: `null` for none, else whether it shows on. */
  readonly on: boolean | null;
  readonly en: string;
  readonly de: string;
}

// The table of the design, in the words of the catalogs.
const STATES: readonly State[] = [
  { mode: 'on', on: true, en: 'Reads images in requests. The picture reader takes 865.5 MB of GPU memory.', de: 'Liest Bilder in Anfragen. Der Bildleser braucht 865,5 MB GPU-Speicher.' },
  { mode: 'off', on: false, en: 'Off. Switched on, the picture reader takes 865.5 MB of GPU memory.', de: 'Aus. Eingeschaltet braucht der Bildleser 865,5 MB GPU-Speicher.' },
  {
    mode: 'fetch',
    on: false,
    en: 'Off. Switching on fetches the picture reader (865.5 MB); it then takes that much GPU memory.',
    de: 'Aus. Beim Einschalten wird der Bildleser geladen (865,5 MB); danach braucht er so viel GPU-Speicher.',
  },
  {
    mode: 'on-demand',
    on: true,
    en: 'Reads images in requests. The picture reader starts with the first picture and holds no GPU memory otherwise.',
    de: 'Liest Bilder in Anfragen. Der Bildleser startet mit dem ersten Bild und belegt sonst keinen GPU-Speicher.',
  },
  {
    mode: 'off-demand',
    on: false,
    en: 'Off. Switched on, the picture reader starts with the first picture and holds no GPU memory otherwise.',
    de: 'Aus. Eingeschaltet startet der Bildleser mit dem ersten Bild und belegt sonst keinen GPU-Speicher.',
  },
  {
    mode: 'fetch-demand',
    on: false,
    en: 'Off. Switching on fetches the picture reader (865.5 MB); it starts with the first picture and holds no GPU memory otherwise.',
    de: 'Aus. Beim Einschalten wird der Bildleser geladen (865,5 MB); er startet mit dem ersten Bild und belegt sonst keinen GPU-Speicher.',
  },
  { mode: 'search', on: false, en: 'Off. Switching on looks for this model’s picture reader and fetches it.', de: 'Aus. Beim Einschalten wird der Bildleser dieses Modells gesucht und geladen.' },
  { mode: 'flag', on: false, en: 'Lets the model read images in requests. The picture reader takes extra GPU memory.', de: 'Nimmt Bilder in Anfragen an. Der Bildleser braucht zusätzlichen GPU-Speicher.' },
  {
    mode: 'flag-unknown',
    on: false,
    en: 'Off. Whether this model file carries a picture reader is not known here; without one the model may not start with images on.',
    de: 'Aus. Ob diese Modelldatei einen Bildleser enthält, ist hier nicht bekannt; ohne ihn startet das Modell mit Bildern womöglich nicht.',
  },
  { mode: 'none', on: null, en: 'This engine does not read images.', de: 'Diese Engine liest keine Bilder.' },
  { mode: 'own', on: null, en: 'No switch: this engine decides by the model whether it reads images.', de: 'Kein Schalter: Diese Engine entscheidet anhand des Modells, ob sie Bilder liest.' },
];

// Edge0: the same table, the words of the processor reader (`?engine=edge0`).
const EDGE0_STATES: readonly State[] = [
  {
    mode: 'on-processor',
    on: true,
    en: 'Reads images in requests. The picture reader runs on the processor and takes no GPU memory.',
    de: 'Liest Bilder in Anfragen. Der Bildleser läuft auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
  {
    mode: 'off-processor',
    on: false,
    en: 'Off. Switched on, the picture reader runs on the processor and takes no GPU memory.',
    de: 'Aus. Eingeschaltet läuft der Bildleser auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
  {
    mode: 'fetch-processor',
    on: false,
    en: 'Off. Switching on fetches the picture reader (865.5 MB); it runs on the processor and takes no GPU memory.',
    de: 'Aus. Beim Einschalten wird der Bildleser geladen (865,5 MB); er läuft auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
  {
    mode: 'old-processor',
    on: false,
    en: 'Off. Switching on fetches the picture reader (865.5 MB); it runs on the processor and takes no GPU memory.',
    de: 'Aus. Beim Einschalten wird der Bildleser geladen (865,5 MB); er läuft auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
];

const vision = (page: Page): Locator => page.locator('#md-vision');
const bar = (page: Page): Locator => page.locator('#md-bar');
const switchOf = (page: Page): Locator => vision(page).getByRole('switch');

async function open(page: Page, query: string, lang: Lang = 'en', model: string = MODEL): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&theme=dark&lang=${lang}${query === '' ? '' : `&${query}`}#/models/${model}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
}

async function rested(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

for (const state of STATES) {
  for (const lang of LANGS) {
    test(`the images row, ${state.mode}, ${lang}: its switch, its line, no overflow in any window, no problem`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `vision=${state.mode}`, lang);
      if (lang !== 'xx') await expect(vision(page)).toContainText(state[lang]);
      if (state.on === null) {
        await expect(switchOf(page)).toHaveCount(0);
      } else {
        await expect(switchOf(page)).toBeEnabled();
        if (state.on) await expect(switchOf(page)).toBeChecked();
        else await expect(switchOf(page)).not.toBeChecked();
      }
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      if (lang !== 'xx') await vision(page).screenshot({ path: shotPath('model-detail-vision', 'row', `${state.mode}-${lang}`) });
      for (const window of WINDOWS) {
        await page.setViewportSize({ width: window.width, height: window.height });
        await vision(page).scrollIntoViewIfNeeded();
        await expect(vision(page), window.name).toBeVisible();
        expect(await overflow(page), window.name).toBeLessThanOrEqual(0);
        const box = await vision(page).boundingBox();
        expect((box?.x ?? 0) + (box?.width ?? 0), `${window.name}: the row is inside the window`).toBeLessThanOrEqual(window.width);
      }
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('a model that can read images has a working switch in every state it can be in, whatever the reader is', async ({ page }) => {
  for (const mode of ['on', 'off', 'fetch', 'search', 'flag', 'flag-unknown', 'on-demand', 'off-demand', 'fetch-demand']) {
    await open(page, `vision=${mode}`);
    await expect(switchOf(page), mode).toBeEnabled();
    await switchOf(page).click();
    await rested(page);
    await expect(bar(page), mode).toContainText(mode === 'on' || mode === 'on-demand' ? 'Images off' : 'Images on');
    await expect(bar(page).getByRole('button', { name: 'Save' }), mode).toBeEnabled();
  }
});

test('the switch is a staged change: the bar names it and what it fetches, and a model that is not running saves it for its next start', async ({ page }) => {
  await open(page, 'vision=fetch');
  await switchOf(page).click();
  await rested(page);
  await expect(switchOf(page)).toBeChecked();
  await expect(bar(page)).toContainText('Images on · fetches 865.5 MB');
  await expect(bar(page)).toContainText('used at the next start of this model');
  await expect(bar(page).getByRole('button', { name: 'Save' })).toBeEnabled();
  await settled(page);
  await bar(page).screenshot({ path: shotPath('model-detail-vision', 'bar', 'staged-fetch-en') });
  // Put back, it is no change.
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Nothing changed');
});

test('the estimate follows the staged switch before anything is applied', async ({ page }) => {
  await open(page, 'vision=off');
  const rail = page.locator('[aria-labelledby="md-rail-title"]');
  const before = await rail.innerText();
  await switchOf(page).click();
  await rested(page);
  const on = await rail.innerText();
  expect(on).not.toBe(before);
  await switchOf(page).click();
  await rested(page);
  expect(await rail.innerText()).toBe(before);
});

test('a running model restarts for the switch, and the bar says so before anything happens', async ({ page }) => {
  await open(page, '', 'en', RUNNING);
  // The model that runs is a Strata row: its reader holds no GPU memory between pictures, and the page says that and not a figure.
  await expect(vision(page)).toContainText('Off. Switching on fetches the picture reader (865.5 MB); it starts with the first picture and holds no GPU memory otherwise.');
  await expect(vision(page)).not.toContainText('that much GPU memory');
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Images on · fetches 865.5 MB');
  await expect(bar(page)).toContainText('restart about');
  await expect(bar(page)).toContainText('memory is saved first');
  await expect(bar(page).getByRole('button', { name: 'Apply and restart' })).toBeEnabled();
  await settled(page);
  await page.screenshot({ path: shotPath('model-detail-vision', 'page', 'staged-running-en') });
});

for (const lang of ['en', 'de'] as const) {
  test(`applying "on" fetches the picture reader: the bar shows it coming down, then the model restarts with images on (${lang})`, async ({ page }) => {
    await open(page, 'visionpace=hold', lang, RUNNING);
    await switchOf(page).click();
    await rested(page);
    await slowCalls(page, 0);
    await bar(page).getByRole('button', { name: lang === 'en' ? 'Apply and restart' : 'Übernehmen und neu starten' }).click();
    const fetching = lang === 'en' ? 'Downloading the picture reader · ' : 'Bildleser wird geladen · ';
    await expect(bar(page)).toContainText(fetching);
    await expect(bar(page).getByRole('progressbar')).toBeVisible();
    await expect.poll(async () => Number(await bar(page).getByRole('progressbar').getAttribute('aria-valuenow'))).toBeGreaterThan(0);
    expect(await sentCalls(page)).toEqual([expect.objectContaining({ action: 'set_vision', key: RUNNING, on: true })]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shotPath('model-detail-vision', 'page', `fetching-${lang}`) });
  });
}

test('applying "on" with the picture reader fetched ends in images on: the row, the bar and the Models list say so', async ({ page }) => {
  await open(page, '', 'en', RUNNING);
  await switchOf(page).click();
  await rested(page);
  await slowCalls(page, 0);
  await bar(page).getByRole('button', { name: 'Apply and restart' }).click();
  await expect(vision(page)).toContainText('Reads images in requests', { timeout: 30_000 });
  await expect(switchOf(page)).toBeChecked();
  await expect(bar(page)).not.toContainText('Downloading the picture reader');
  const sent = (await sentCalls(page)).map((call) => (call as { action: string }).action);
  expect(sent.indexOf('set_vision')).toBeGreaterThanOrEqual(0);
  expect(sent.indexOf('set_vision')).toBeLessThan(sent.indexOf('control'));
  // Off again: the reader is here now, so nothing is fetched, and the bar still says a restart follows.
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Images off');
  await expect(bar(page)).not.toContainText('fetches');
  await expect(bar(page)).toContainText('restart about');
});

test('"off" is sent as one action and the row says what it costs to switch on again', async ({ page }) => {
  await open(page, 'vision=on');
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Images off');
  await slowCalls(page, 0);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(vision(page)).toContainText('Off. Switched on, the picture reader takes 865.5 MB of GPU memory.');
  expect(await sentCalls(page)).toEqual([expect.objectContaining({ action: 'set_vision', key: MODEL, on: false })]);
});

test('no picture reader found: the bar says so with "Choose file…", and the choice is sent again with the file', async ({ page }) => {
  await open(page, 'vision=search&visionrefusal=no_projector_found');
  await switchOf(page).click();
  await rested(page);
  await slowCalls(page, 0);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page)).toContainText('No picture reader was found for this model. Choose its projector file (mmproj-….gguf).');
  await expect(bar(page).getByRole('alert')).toBeVisible();
  // What was chosen stays where it is, so that it can be sent again.
  await expect(switchOf(page)).toBeChecked();
  await expect(bar(page).getByRole('button', { name: 'Choose file…' })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('model-detail-vision', 'page', 'no-projector-en') });
  await bar(page).getByRole('button', { name: 'Choose file…' }).click();
  await expect(vision(page)).toContainText('Lets the model read images in requests', { timeout: 15_000 });
  const sent = await sentCalls(page);
  expect(sent.at(-1)).toEqual(expect.objectContaining({ action: 'set_vision', key: MODEL, on: true, file: expect.stringMatching(/\.gguf$/) }));
  await expect(bar(page)).not.toContainText('No picture reader was found');
});

test('the German words of the refusal and its way out', async ({ page }) => {
  await open(page, 'vision=search&visionrefusal=no_projector_found', 'de');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Speichern' }).click();
  await expect(bar(page)).toContainText('Für dieses Modell wurde kein Bildleser gefunden. Die Projektor-Datei (mmproj-….gguf) wählen.');
  await expect(bar(page).getByRole('button', { name: 'Datei wählen…' })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('model-detail-vision', 'page', 'no-projector-de') });
});

test('a Strata install without its picture reader program: the sentence names Strata, and no file to choose', async ({ page }) => {
  await open(page, 'engine=strata-bare&vision=fetch-demand&visionrefusal=vision_encoder_missing');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page)).toContainText('This Strata install has no picture reader program (strata-vision). Reinstall Strata under Engines, then switch images on.');
  await expect(bar(page).getByRole('button', { name: 'Choose file…' })).toHaveCount(0);
});

test('any other failure of the download says so and points to the logs', async ({ page }) => {
  await open(page, 'vision=fetch&visionrefusal=failed');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page)).toContainText('Downloading the picture reader failed. Details are in the logs.');
  await expect(bar(page).getByRole('button', { name: 'Choose file…' })).toHaveCount(0);
});

// --- Edge0: the same switch, its reader on the processor --------------------------------------------------

for (const state of EDGE0_STATES) {
  for (const lang of LANGS) {
    test(`an Edge0 row, images ${state.mode}, ${lang}: a live switch, the line of the processor reader, no overflow in any window`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `engine=edge0&vision=${state.mode}`, lang);
      if (lang !== 'xx') await expect(vision(page)).toContainText(state[lang]);
      await expect(switchOf(page)).toBeEnabled();
      if (state.on === true) await expect(switchOf(page)).toBeChecked();
      else await expect(switchOf(page)).not.toBeChecked();
      // Nothing of a figure of GPU memory, and nothing of "does not read images".
      await expect(vision(page)).not.toContainText(/MB of GPU memory|that much GPU memory|MB GPU-Speicher|so viel GPU-Speicher|does not read images|liest keine Bilder/);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      for (const window of WINDOWS) {
        await page.setViewportSize({ width: window.width, height: window.height });
        await vision(page).scrollIntoViewIfNeeded();
        await expect(vision(page), window.name).toBeVisible();
        expect(await overflow(page), window.name).toBeLessThanOrEqual(0);
        const box = await vision(page).boundingBox();
        expect((box?.x ?? 0) + (box?.width ?? 0), `${window.name}: the row is inside the window`).toBeLessThanOrEqual(window.width);
      }
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('an Edge0 row has a working switch in every state it can be in: staged on and off, with the bar saying what it fetches', async ({ page }) => {
  for (const mode of ['on-processor', 'off-processor', 'fetch-processor', 'old-processor']) {
    await open(page, `engine=edge0&vision=${mode}`);
    await expect(switchOf(page), mode).toBeEnabled();
    await switchOf(page).click();
    await rested(page);
    await expect(bar(page), mode).toContainText(mode === 'on-processor' ? 'Images off' : 'Images on');
    await expect(bar(page).getByRole('button', { name: 'Save' }), mode).toBeEnabled();
  }
  await open(page, 'engine=edge0&vision=fetch-processor');
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Images on · fetches 865.5 MB');
  await expect(bar(page)).toContainText('used at the next start of this model');
  // Put back, it is no change.
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Nothing changed');
});

test('the memory panel counts nothing of the reader for Edge0, where it does for a reader on the card', async ({ page }) => {
  await open(page, 'engine=edge0&vision=off-processor');
  const rail = page.locator('[aria-labelledby="md-rail-title"]');
  const before = await rail.innerText();
  await switchOf(page).click();
  await rested(page);
  expect(await rail.innerText(), 'on: the card holds the same').toBe(before);
  await switchOf(page).click();
  await rested(page);
  expect(await rail.innerText()).toBe(before);
  // llama.cpp, whose reader stands on the card, moves it (the test above).
  await open(page, 'vision=off');
  const llama = await rail.innerText();
  await switchOf(page).click();
  await rested(page);
  expect(await rail.innerText()).not.toBe(llama);
});

for (const lang of ['en', 'de'] as const) {
  test(`switching an Edge0 row on fetches the reader file with its progress, then the line says it reads images (${lang})`, async ({ page }) => {
    const save = lang === 'en' ? 'Save' : 'Speichern';
    await open(page, 'engine=edge0&vision=fetch-processor&visionpace=hold', lang);
    await switchOf(page).click();
    await rested(page);
    await slowCalls(page, 0);
    await bar(page).getByRole('button', { name: save }).click();
    await expect(bar(page)).toContainText(lang === 'en' ? 'Downloading the picture reader · ' : 'Bildleser wird geladen · ');
    await expect(bar(page).getByRole('progressbar')).toBeVisible();
    await expect.poll(async () => Number(await bar(page).getByRole('progressbar').getAttribute('aria-valuenow'))).toBeGreaterThan(0);
    expect(await sentCalls(page)).toEqual([expect.objectContaining({ action: 'set_vision', key: MODEL, on: true })]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    // Not held: it comes down, the row is written, and the page says where the reader runs.
    await open(page, 'engine=edge0&vision=fetch-processor', lang);
    await switchOf(page).click();
    await rested(page);
    await bar(page).getByRole('button', { name: save }).click();
    await expect(vision(page)).toContainText(
      lang === 'en'
        ? 'Reads images in requests. The picture reader runs on the processor and takes no GPU memory.'
        : 'Liest Bilder in Anfragen. Der Bildleser läuft auf dem Prozessor und braucht keinen GPU-Speicher.',
      { timeout: 30_000 },
    );
    await expect(switchOf(page)).toBeChecked();
  });
}

test('an Edge0 row switches off as one action, and the row says it runs on the processor when switched on again', async ({ page }) => {
  await open(page, 'engine=edge0&vision=on-processor');
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Images off');
  await slowCalls(page, 0);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(vision(page)).toContainText('Off. Switched on, the picture reader runs on the processor and takes no GPU memory.');
  await expect(switchOf(page)).not.toBeChecked();
  expect(await sentCalls(page)).toEqual([expect.objectContaining({ action: 'set_vision', key: MODEL, on: false })]);
});

for (const lang of ['en', 'de'] as const) {
  test(`an Edge0 install that predates the reader program: the refusal names Edge0 and the way out, and offers no file (${lang})`, async ({ page }) => {
    await open(page, 'engine=edge0&vision=old-processor', lang);
    await switchOf(page).click();
    await rested(page);
    await bar(page).getByRole('button', { name: lang === 'en' ? 'Save' : 'Speichern' }).click();
    await expect(bar(page)).toContainText(
      lang === 'en'
        ? 'This Edge0 install has no picture reader program (strata-vision). Reinstall Edge0 under Engines, then switch images on.'
        : 'Dieser Edge0-Installation fehlt das Bildleser-Programm (strata-vision). Edge0 unter Engines neu installieren, dann Bilder einschalten.',
    );
    await expect(bar(page).getByRole('alert')).toBeVisible();
    await expect(bar(page).getByRole('button', { name: lang === 'en' ? 'Choose file…' : 'Datei wählen…' })).toHaveCount(0);
    // What was chosen stays where it is, and the way out is a screen of the product: Engines.
    await expect(switchOf(page)).toBeChecked();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    for (const window of WINDOWS) {
      await page.setViewportSize({ width: window.width, height: window.height });
      expect(await overflow(page), window.name).toBeLessThanOrEqual(0);
      const box = await bar(page).boundingBox();
      expect((box?.y ?? 0) + (box?.height ?? 0), `${window.name}: the bar is inside the window`).toBeLessThanOrEqual(window.height);
    }
  });
}

test('the same refusal comes from any Edge0 row whose engine lacks the program, whatever the reader file', async ({ page }) => {
  await open(page, 'engine=edge0&vision=off-processor&visionrefusal=vision_encoder_missing');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page)).toContainText('This Edge0 install has no picture reader program (strata-vision). Reinstall Edge0 under Engines, then switch images on.');
});

for (const lang of ['en', 'de'] as const) {
  test(`the Models list tags an Edge0 model that reads images, and leaves one with images off (${lang})`, async ({ page }) => {
    const word = lang === 'en' ? 'Images' : 'Bilder';
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto(`/?scenario=ready&theme=dark&lang=${lang}&engine=edge0&vision=on-processor#/models`);
    await ready(page);
    await expect(page.getByText(word, { exact: true })).toHaveCount(1);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.goto(`/?scenario=ready&theme=dark&lang=${lang}&engine=edge0&vision=off-processor#/models`);
    await ready(page);
    await expect(page.getByText('Aster 35B-A3B').first()).toBeVisible();
    await expect(page.getByText(word, { exact: true })).toHaveCount(0);
  });
}

test('the Expert row of the projector reads the same facts as the switch', async ({ page }) => {
  await open(page, 'vision=on&mode=expert');
  await expect(page.locator('#md-x-vision')).toContainText('On');
  await open(page, 'vision=off&mode=expert');
  await expect(page.locator('#md-x-vision')).toContainText('Off');
});

for (const lang of ['en', 'de'] as const) {
  test(`the Models list tags a model that reads images (${lang})`, async ({ page }) => {
    const word = lang === 'en' ? 'Images' : 'Bilder';
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto(`/?scenario=ready&theme=dark&lang=${lang}&vision=on#/models`);
    await ready(page);
    const card = page.locator('li, article, div').filter({ has: page.getByText('Aster 35B-A3B') }).filter({ hasText: word }).first();
    await expect(card).toContainText(word);
    // The tag follows the daemon's word for the row, not a capability word: another model has none.
    await expect(page.getByText(word, { exact: true })).toHaveCount(1);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shotPath('model-detail-vision', 'models', `tag-${lang}`) });
  });
}

for (const lang of ['de', 'xx'] as const) {
  test(`the longest words of the apply bar fit the small windows: the staged fetch, the progress and the refusal (${lang})`, async ({ page }) => {
    for (const window of WINDOWS) {
      await page.setViewportSize({ width: window.width, height: window.height });
      // The staged change, with what it fetches and that the running model restarts.
      await open(page, 'visionpace=hold', lang, RUNNING);
      await switchOf(page).click();
      await rested(page);
      expect(await overflow(page), `${window.name}: staged`).toBeLessThanOrEqual(0);
      // The picture reader coming down.
      await bar(page).getByRole('button').last().click();
      await expect(bar(page).getByRole('progressbar')).toBeVisible();
      await expect.poll(async () => Number(await bar(page).getByRole('progressbar').getAttribute('aria-valuenow'))).toBeGreaterThan(0);
      expect(await overflow(page), `${window.name}: fetching`).toBeLessThanOrEqual(0);
      const box = await bar(page).boundingBox();
      expect((box?.y ?? 0) + (box?.height ?? 0), `${window.name}: the bar is inside the window`).toBeLessThanOrEqual(window.height);
      // The refusal, with the way out.
      await open(page, 'vision=search&visionrefusal=no_projector_found', lang);
      await switchOf(page).click();
      await rested(page);
      await bar(page).getByRole('button').last().click();
      await expect(bar(page).getByRole('alert')).toBeVisible();
      await expect(bar(page).getByRole('button')).toHaveCount(3);
      expect(await overflow(page), `${window.name}: refused`).toBeLessThanOrEqual(0);
      const refused = await bar(page).boundingBox();
      expect((refused?.y ?? 0) + (refused?.height ?? 0), `${window.name}: the bar is inside the window`).toBeLessThanOrEqual(window.height);
    }
  });
}

test('any other failure says the product\'s general words with the logs, whether the switch was turned on or off', async ({ page }) => {
  for (const mode of ['fetch', 'on']) {
    await open(page, `vision=${mode}&visionrefusal=error`);
    await switchOf(page).click();
    await rested(page);
    await bar(page).getByRole('button', { name: 'Save' }).click();
    await expect(bar(page), mode).toContainText('An error occurred. Details are in the logs.');
    await expect(bar(page), mode).not.toContainText('Downloading the picture reader failed');
    await expect(bar(page).getByRole('button', { name: 'Open logs' }), mode).toBeVisible();
    await expect(bar(page).getByRole('button', { name: 'Choose file…' }), mode).toHaveCount(0);
  }
  await open(page, 'vision=fetch&visionrefusal=error', 'de');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Speichern' }).click();
  await expect(bar(page)).toContainText('Ein Fehler ist aufgetreten. Details stehen in den Logs.');
  await expect(bar(page).getByRole('button', { name: 'Logs öffnen' })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('model-detail-vision', 'page', 'error-de') });
});

test('a cancel says nothing: no sentence, and the change stays staged', async ({ page }) => {
  await open(page, 'vision=fetch&visionrefusal=cancelled');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page)).toContainText('Images on · fetches 865.5 MB');
  await expect(bar(page).getByRole('alert')).toHaveCount(0);
  await expect(bar(page)).not.toContainText('failed');
  await expect(bar(page)).not.toContainText('error occurred');
  await expect(switchOf(page)).toBeChecked();
  await expect(bar(page).getByRole('button', { name: 'Save' })).toBeEnabled();
});

test('the edit that was saved is applied when only the switch fails: the bar says so, and the switch stays staged', async ({ page }) => {
  // The model does not run, so the saved edit is for its next start; that a running model restarts with it is the unit test's (`visionFailures.test.tsx`).
  await open(page, 'vision=search&visionrefusal=error');
  await page.getByRole('slider').focus();
  await page.keyboard.press('ArrowLeft');
  await rested(page);
  await switchOf(page).click();
  await rested(page);
  await expect(bar(page)).toContainText('Memory 256K → 200K');
  await slowCalls(page, 0);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page)).toContainText('The other changes are applied; images were not switched. An error occurred. Details are in the logs.');
  await expect(bar(page).getByRole('alert')).toBeVisible();
  // The memory was written; the images change is all that is left, and it can be tried again.
  expect((await sentCalls(page)).map((call) => (call as { action: string }).action)).toEqual(['edit_model', 'set_vision']);
  await expect(bar(page)).not.toContainText('Memory 256K → 200K');
  await expect(switchOf(page)).toBeChecked();
  await expect(page.locator('#md-context').locator('b').first()).toHaveText('200K');
  await expect(bar(page).getByRole('button', { name: 'Discard' })).toBeVisible();
  await expect(bar(page).getByRole('button', { name: 'Open logs' })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('model-detail-vision', 'page', 'partly-applied-en') });
});

test('a reader that has to be looked for says so until bytes come, then shows how far they have', async ({ page }) => {
  await open(page, 'vision=search&visionpace=look');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page)).toContainText('Looking for the picture reader…');
  await expect(bar(page).getByRole('progressbar')).toHaveCount(0);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('model-detail-vision', 'page', 'looking-en') });
  // Where the reader is found, its bytes come and the bar follows them to the end.
  await open(page, 'vision=search');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Save' }).click();
  await expect(bar(page).getByRole('progressbar')).toBeVisible({ timeout: 10_000 });
  await expect(bar(page)).toContainText('Downloading the picture reader · ');
  await expect(vision(page)).toContainText('Reads images in requests', { timeout: 20_000 });
});

test('the German words of the looking phase', async ({ page }) => {
  await open(page, 'vision=search&visionpace=look', 'de');
  await switchOf(page).click();
  await rested(page);
  await bar(page).getByRole('button', { name: 'Speichern' }).click();
  await expect(bar(page)).toContainText('Bildleser wird gesucht …');
});
