import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The model card archive in the window (AR2): the Archive filter and its count, the archived card
// muted with the line of its archive and absent from the normal list, the "Archive…" dialog with the
// plan (a file shared with another card, a file outside the model folder, a file already gone) and the
// origin (recorded, proposed from the card's note, or none), the three actions of an archived card
// ("Download again", "Choose file…", "Delete card"), and the diagnostics' "Archive" per row with
// "Archive all N" on the count line. Fixture mode only, headless; screenshots go to
// target/desktop-shots/models-archive/, and the review shots of the brief to target/agent/shots/.

/** Opens the Models page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, route = '#/models'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark${route}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const cards = (page: Page): Locator => page.getByRole('main').getByRole('list').getByRole('listitem');
const card = (page: Page, name: string): Locator => cards(page).filter({ has: page.getByRole('heading', { name }) });
const dialog = (page: Page): Locator => page.getByRole('dialog');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const filter = (page: Page, name: RegExp): Locator => page.getByRole('tab', { name });
const menu = (page: Page, model: string, words: Words): Locator =>
  card(page, model).getByRole('button', { name: words.more(model) });

/** The words of one language, as the spec reads them. */
interface Words {
  readonly more: (model: string) => string;
  readonly archive: string;
  readonly all: RegExp;
  readonly archiveFilter: RegExp;
  readonly line: (date: string, size: string) => string;
  readonly title: (model: string) => string;
  readonly deleted: string;
  readonly stays: string;
  readonly origin: string;
  readonly estimate: string;
  readonly confirm: string;
  readonly cancel: string;
  readonly download: string;
  readonly choose: string;
  readonly delete: string;
  readonly done: (model: string) => string;
  readonly back: (model: string) => string;
  readonly archiveAll: (count: number) => string;
  readonly bulkTitle: (count: number) => string;
  readonly bulkBody: string;
  readonly bulkDone: (count: number) => string;
  readonly nothingShared: string;
  readonly reasonDefault: string;
  readonly reasonFallback: string;
  readonly reasonRunning: string;
  readonly needFix: (count: number, total: number) => string;
}

const WORDS: Record<'en' | 'de', Words> = {
  en: {
    more: (model: string) => `More actions for ${model}`,
    archive: 'Archive…',
    all: /^All\b/,
    archiveFilter: /^Archive\b/,
    line: (date: string, size: string) => `Archived · ${date} · ${size} freed`,
    title: (model: string) => `Archive ${model}?`,
    deleted: 'Deleted',
    stays: 'Stays',
    origin: 'Where it came from',
    estimate: 'The list is what the catalog says the model’s files are now: a plan, not a scan of the disk.',
    confirm: 'Archive',
    cancel: 'Cancel',
    download: 'Download again',
    choose: 'Choose file…',
    delete: 'Delete card',
    done: (model: string) => `${model} was archived`,
    back: (model: string) => `${model} is a model again`,
    archiveAll: (count: number) => `Archive all ${String(count)}`,
    bulkTitle: (count: number) => `Archive ${String(count)} cards?`,
    bulkBody: 'Their files are already gone, so nothing is deleted.',
    nothingShared: 'Nothing is deleted: another card uses this file, so it stays on this PC.',
    bulkDone: (count: number) => `The ${String(count)} cards were archived`,
    reasonDefault: 'The default model: name another default first',
    reasonFallback: 'The fallback model: name another fallback first',
    reasonRunning: 'The model that runs: unload it first',
    needFix: (count: number, total: number) => `${String(count)} of ${String(total)} models need a fix`,
  },
  de: {
    more: (model: string) => `Weitere Aktionen für ${model}`,
    archive: 'Archivieren…',
    all: /^Alle\b/,
    archiveFilter: /^Archiv\b/,
    line: (date: string, size: string) => `Archiviert · ${date} · ${size} freigegeben`,
    title: (model: string) => `${model} archivieren?`,
    deleted: 'Gelöscht',
    stays: 'Bleibt',
    origin: 'Woher sie kam',
    estimate: 'Die Liste sagt, was der Katalog heute als Dateien des Modells nennt: ein Plan, keine Prüfung der Platte.',
    confirm: 'Archivieren',
    cancel: 'Abbrechen',
    download: 'Erneut herunterladen',
    choose: 'Datei wählen…',
    delete: 'Karte löschen',
    done: (model: string) => `${model} wurde archiviert`,
    back: (model: string) => `${model} ist wieder ein Modell`,
    archiveAll: (count: number) => `Alle ${String(count)} archivieren`,
    bulkTitle: (count: number) => `${String(count)} Karten archivieren?`,
    bulkBody: 'Ihre Dateien sind schon weg, es wird also nichts gelöscht.',
    nothingShared: 'Es wird nichts gelöscht: Eine andere Karte nutzt diese Datei, sie bleibt auf diesem PC.',
    bulkDone: (count: number) => `Die ${String(count)} Karten wurden archiviert`,
    reasonDefault: 'Das Standardmodell: erst ein anderes Standardmodell wählen',
    reasonFallback: 'Das Ausweichmodell: erst ein anderes Ausweichmodell wählen',
    reasonRunning: 'Das laufende Modell: erst entladen',
    needFix: (count: number, total: number) => `${String(count)} von ${String(total)} Modellen müssen behoben werden`,
  },
} as const;

/** The number a filter chip carries beside its word. */
async function chipCount(page: Page, name: RegExp): Promise<number> {
  const text = await filter(page, name).innerText();
  const found = /\d+/.exec(text.replace(/\s/g, ''));
  return Number(found?.[0] ?? '-1');
}

/** A card's line, with the unit spaces of the formatter read as plain blanks, so the words are what
 * the spec compares and the spacing is not. */
async function lineText(line: Locator): Promise<string> {
  return (await line.innerText()).replace(/\u00a0/g, ' ');
}

/** Every action the page sends from now on, in order, with its payload. */
async function recordActions(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'ibSent', sent);
    const dispatch = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return dispatch(action);
    };
  });
}

function sent(page: Page): Promise<{ action: string; key?: string; keys?: string[]; source?: unknown }[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'ibSent') as { action: string }[])]);
}

// The fixture's archived cards, and the date each one carries.
const ARCHIVED = ['Iron 9B', 'Jade 7B', 'Slate 12B'] as const;

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test.describe(`the archive in ${lang}`, () => {
    test('the Archive chip counts the archived cards, and the normal list holds none of them', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=archived&lang=${lang}`);

      expect(await chipCount(page, words.all)).toBe(14);
      expect(await chipCount(page, words.archiveFilter)).toBe(3);
      for (const name of ARCHIVED) await expect(card(page, name)).toHaveCount(0);

      await filter(page, words.archiveFilter).click();
      await expect(cards(page)).toHaveCount(3);
      for (const name of ARCHIVED) {
        const line = card(page, name).locator('[data-archived-line]');
        await expect(line).toBeVisible();
        await expect(card(page, name)).toHaveAttribute('data-archived', '');
      }
      // The line of the card: when its data went, and what that freed, in the locale's own date.
      const date = new Intl.DateTimeFormat(lang === 'en' ? 'en-US' : 'de-DE', { dateStyle: 'medium' }).format(new Date('2026-11-02T18:05:00Z'));
      const iron = card(page, 'Iron 9B').locator('[data-archived-line]');
      expect(await lineText(iron)).toBe(words.line(date, lang === 'en' ? '12.8 GB' : '12,8 GB'));
      // A card whose file was already gone freed nothing: the line names the date alone, no "0 B".
      const jade = card(page, 'Jade 7B').locator('[data-archived-line]');
      expect(await lineText(jade)).not.toMatch(/\b0 B\b/);
      // An archived card has no fit verdict and no start action of any kind (a model runs in this
      // scenario, so the live list would say "Switch"; an archived card says nothing).
      await expect(card(page, 'Iron 9B')).not.toContainText('Fits the graphics card');
      for (const name of ARCHIVED) {
        await expect(card(page, name).getByRole('button', { name: lang === 'en' ? /^(Load|Switch|Retry)\b/ : /^(Laden|Wechseln|Erneut)\b/ })).toHaveCount(0);
      }

      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('models-archive', `filter-${lang}`, `dark-${lang}`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('the entry is disabled with its reason for the default, the fallback and the model that runs', async ({ page }) => {
      await open(page, `scenario=archived&lang=${lang}`);
      // The catalog's default, the fallback the saved catalog names, and the two models that run
      // (the daemon's, and the approval sidecar's): every one is refused, each with its own reason.
      const held = [
        ['Aster 35B-A3B', words.reasonDefault],
        ['Borealis 27B', words.reasonFallback],
        ['Halo E4B', words.reasonRunning],
      ] as const;
      for (const [model, reason] of held) {
        await menu(page, model, words).click();
        const item = page.getByRole('menuitem', { name: new RegExp(`^${words.archive.replace('…', '')}`) });
        await expect(item).toBeVisible();
        await expect(item).toBeDisabled();
        await expect(item).toContainText(reason);
        await page.keyboard.press('Escape');
      }
      // A row the service would accept gets a plain entry.
      await menu(page, 'Kelp 9B', words).click();
      await expect(page.getByRole('menuitem', { name: words.archive })).toBeEnabled();
      await page.keyboard.press('Escape');
    });

    test('the dialog lists what is deleted and what stays because another card uses it (D1)', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=archived&lang=${lang}`);
      await recordActions(page);

      await menu(page, 'Lake 7B A', words).click();
      await page.getByRole('menuitem', { name: words.archive }).click();
      await expect(dialog(page).getByRole('heading', { name: words.title('Lake 7B A') })).toBeVisible();
      await expect(dialog(page).getByRole('heading', { name: words.deleted, exact: true })).toBeVisible();
      await expect(dialog(page).getByRole('heading', { name: words.stays, exact: true })).toBeVisible();
      const stays = dialog(page).getByText(lang === 'en' ? /used by Lake 7B B/ : /wird von Lake 7B B genutzt/);
      await expect(stays).toBeVisible();
      // The "Deleted" section says, in words, why nothing goes: the file stays for the other card.
      await expect(dialog(page)).toContainText(words.nothingShared);
      await expect(dialog(page).getByText('lake-7b/lake-7b.gguf')).toBeVisible();
      await expect(dialog(page).getByText(words.estimate)).toBeVisible();

      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('models-archive', `dialog-shared-${lang}`, `dark-${lang}`) });

      await dialog(page).getByRole('button', { name: words.confirm, exact: true }).click();
      await expect(dialog(page)).toHaveCount(0);
      const sentActions = await sent(page);
      expect(sentActions).toEqual([{ action: 'archive_model', key: 'lake-7b-a', source: null }]);
      await expect(toasts(page).getByText(words.done('Lake 7B A'))).toBeVisible();
      // The card left the normal list, and the count moved.
      await expect(card(page, 'Lake 7B A')).toHaveCount(0);
      expect(await chipCount(page, words.all)).toBe(13);
      expect(await chipCount(page, words.archiveFilter)).toBe(4);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('the origin is proposed from the card’s note, and only written when it is confirmed (D3)', async ({ page }) => {
      await open(page, `scenario=archived&lang=${lang}`);
      await recordActions(page);

      await menu(page, 'Isle 13B', words).click();
      await page.getByRole('menuitem', { name: words.archive }).click();
      await expect(dialog(page).getByText(lang === 'en' ? /Found in the card’s note: acme-labs\/Isle-13B-GGUF/ : /Im Hinweis der Karte gefunden: acme-labs\/Isle-13B-GGUF/)).toBeVisible();
      const box = dialog(page).getByRole('checkbox');
      await expect(box).toBeChecked();
      await expect(box).toHaveAccessibleName(lang === 'en' ? 'Save this origin on the card' : 'Diese Herkunft auf der Karte speichern');

      // Unticked: the archive writes no origin, and the card comes back through "Choose file…" only.
      await box.uncheck();
      await dialog(page).getByRole('button', { name: words.confirm, exact: true }).click();
      expect(await sent(page)).toEqual([{ action: 'archive_model', key: 'isle-13b', source: null }]);

      // A card with a recorded origin states it, with no box to confirm.
      await filter(page, words.archiveFilter).click();
      await menu(page, 'Isle 13B', words).click();
      await expect(page.getByRole('menuitem', { name: words.choose })).toBeVisible();
      await page.keyboard.press('Escape');
    });

    test('Download again asks the recorded origin and ends with the card a model again', async ({ page }) => {
      await open(page, `scenario=archived&lang=${lang}&hf=fast`);
      await recordActions(page);
      await filter(page, words.archiveFilter).click();

      await menu(page, 'Iron 9B', words).click();
      await expect(page.getByRole('menuitem', { name: words.download })).toBeVisible();
      await page.getByRole('menuitem', { name: words.download }).click();

      // The download of the recorded file, then the unarchive, and the card is in the normal list.
      await expect(toasts(page).getByText(words.back('Iron 9B'))).toBeVisible({ timeout: 20_000 });
      const actions = await sent(page);
      expect(actions.map((one) => one.action)).toEqual(['download_model', 'unarchive_model']);
      expect(actions[0]).toMatchObject({
        action: 'download_model',
        repo: 'acme-labs/Iron-9B-GGUF',
        file: 'iron-9b.gguf',
        expected_sha256: expect.stringMatching(/^[0-9a-f]{64}$/),
      });
      expect(await chipCount(page, words.archiveFilter)).toBe(2);
      await filter(page, words.all).click();
      await expect(card(page, 'Iron 9B')).toHaveCount(1);
    });

    test('Choose file… sets the row’s file and brings the card back', async ({ page }) => {
      await open(page, `scenario=archived&lang=${lang}`);
      await recordActions(page);
      await filter(page, words.archiveFilter).click();

      await menu(page, 'Jade 7B', words).click();
      // The card records no origin, so it has no "Download again": the picker is its only way back.
      await expect(page.getByRole('menuitem', { name: words.download })).toHaveCount(0);
      await page.getByRole('menuitem', { name: words.choose }).click();

      await expect(toasts(page).getByText(words.back('Jade 7B'))).toBeVisible();
      expect(await calls(page)).toContain('pickPath file');
      const actions = await sent(page);
      expect(actions.map((one) => one.action)).toEqual(['edit_model', 'unarchive_model']);
      expect(actions[0]).toMatchObject({ action: 'edit_model', key: 'jade-7b', fields: { file: '~/models/picked-model/picked-model-q4.gguf' } });
      expect(await chipCount(page, words.archiveFilter)).toBe(2);
    });

    test('Delete card takes the card out of the list and deletes no file', async ({ page }) => {
      await open(page, `scenario=archived&lang=${lang}`);
      await recordActions(page);
      await filter(page, words.archiveFilter).click();

      await menu(page, 'Slate 12B', words).click();
      await page.getByRole('menuitem', { name: words.delete }).click();
      await expect(dialog(page).getByRole('heading', { name: new RegExp(`Slate 12B`) })).toBeVisible();
      // An archived card has no file to offer, so the dialog holds no box.
      await expect(dialog(page).getByRole('checkbox')).toHaveCount(0);
      await dialog(page).getByRole('button', { name: lang === 'en' ? 'Remove' : 'Entfernen', exact: true }).click();
      const actions = await sent(page);
      expect(actions).toEqual([{ action: 'remove_model', key: 'slate-12b', delete_artifact: false }]);
      expect(await chipCount(page, words.archiveFilter)).toBe(2);
    });
  });
}

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test(`the diagnostics archives the rows whose file is missing, one at a time and all at once (${lang})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=archived&lang=${lang}&doctor=validation`, '#/settings');
    const row = page.locator('[data-setting="diagnostics-check"]');
    await row.scrollIntoViewIfNeeded();

    await row.getByRole('button', { name: words === WORDS.en ? 'Check every model strictly' : 'Alle Modelle streng prüfen', exact: true }).click();
    await expect(row.locator('[data-need-fix]')).toContainText(words.needFix(3, 17));
    const items = row.getByRole('list').getByRole('listitem');
    await expect(items).toHaveCount(3);
    // The two rows whose file is gone carry the archive's entry; the engine row does not.
    await expect(items.filter({ has: page.getByRole('button', { name: words === WORDS.en ? 'Archive' : 'Archivieren', exact: true }) })).toHaveCount(2);
    // The count line carries the bulk form, and it counts the two, not the three.
    await expect(row.getByRole('button', { name: words.archiveAll(2), exact: true })).toBeVisible();

    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await row.scrollIntoViewIfNeeded();
    await page.screenshot({ path: shotPath('models-archive', `diagnostics-${lang}`, `dark-${lang}`) });

    await recordActions(page);
    await row.getByRole('button', { name: words.archiveAll(2), exact: true }).click();
    await expect(dialog(page).getByRole('heading', { name: words.bulkTitle(2) })).toBeVisible();
    await expect(dialog(page)).toContainText(words.bulkBody);
    await expect(dialog(page).getByRole('list').getByRole('listitem')).toHaveCount(2);
    await page.screenshot({ path: shotPath('models-archive', `diagnostics-confirm-${lang}`, `dark-${lang}`) });

    await dialog(page).getByRole('button', { name: words.archiveAll(2), exact: true }).click();
    await expect(toasts(page).getByText(words.bulkDone(2))).toBeVisible();
    expect(await sent(page)).toEqual([{ action: 'archive_models', keys: ['gale-code-24b', 'onyx-9b'] }]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('the model page carries the same door: the archive dialog and the archived line', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  const words = WORDS.en;
  await open(page, 'scenario=archived&lang=en');
  await filter(page, words.archiveFilter).click();
  await card(page, 'Iron 9B').getByRole('heading', { name: 'Iron 9B' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Iron 9B' })).toBeVisible();
  await ready(page);
  // The page of an archived card: the line of the archive in its state, no start, and the menu's ways back.
  const head = page.locator('[data-archived]').first();
  await expect(head).toContainText('Archived ·');
  await expect(head.getByRole('button', { name: /^Start$/ })).toHaveCount(0);
  await page.getByRole('button', { name: words.more('Iron 9B') }).click();
  await expect(page.getByRole('menuitem', { name: words.download })).toBeVisible();
  await expect(page.getByRole('menuitem', { name: words.choose })).toBeVisible();
  await page.keyboard.press('Escape');

  // A live model's page offers "Archive…" and opens the same dialog.
  await page.goto('/?scenario=archived&lang=en&theme=dark#/models/kelp-9b');
  await ready(page);
  await page.getByRole('button', { name: words.more('Kelp 9B') }).click();
  await page.getByRole('menuitem', { name: words.archive }).click();
  await expect(dialog(page).getByRole('heading', { name: words.title('Kelp 9B') })).toBeVisible();
  await expect(dialog(page)).toContainText('kelp-9b/kelp-9b.gguf');

  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  await page.screenshot({ path: shotPath('models-archive', 'model-page-dialog', 'dark-en') });
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

test('an archived card is counted neither in the head nor in the sidebar', async ({ page }) => {
  // WIN-128: the head said "4 Modelle · 183 GB" and the sidebar "5" with one card archived.
  await page.goto('/?scenario=archived&lang=en&mode=simple#/models');
  await ready(page);
  const head = (await page.getByRole('heading', { level: 1 }).locator('xpath=following-sibling::p').textContent()) ?? '';
  const count = Number(/^(\d+) models? on this PC/.exec(head)?.[1] ?? 'NaN');
  expect(count).toBeGreaterThan(0);
  const nav = page.getByRole('navigation').getByRole('link', { name: /Models/ });
  await expect(nav).toContainText(String(count));
});
