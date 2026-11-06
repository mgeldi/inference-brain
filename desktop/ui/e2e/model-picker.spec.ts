import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The model picker (a combobox): a searchable, scrollable list of the models, used by the Roles
// editor, the start page's "Switch model" and the approval sidecar. These specs run it over the
// `many-models` scenario (a catalog of 150 rows, 60 of them with their files, their engine or
// their fit missing): the list scrolls to its last row, a search narrows it, the rows that cannot
// start sit behind a toggle with their reason, and a choice is written. The pictures go to
// target/desktop-shots/model-picker/ at 1280 x 800, in English and German.

test.use({ viewport: { width: 1280, height: 800 } });

type Lang = Exclude<(typeof LANGS)[number], 'xx'>;
type Theme = (typeof THEMES)[number];

const WORDS = {
  en: {
    addRole: 'Add role',
    editorTitle: 'New role',
    model: 'Model',
    toggle: /Show models that are not ready \((\d+)\)/,
    noMatch: 'No model matches',
    file: 'File missing',
    engine: 'Engine missing',
    fit: 'Does not fit',
    loaded: 'Loaded',
    switchModel: 'Switch model',
    placeholder: 'Choose a model',
    search: 'Search by name, quant, memory (context) or engine',
  },
  de: {
    addRole: 'Rolle anlegen',
    editorTitle: 'Neue Rolle',
    model: 'Modell',
    toggle: /Modelle zeigen, die nicht bereit sind \((\d+)\)/,
    noMatch: 'Kein Modell passt zu',
    file: 'Datei fehlt',
    engine: 'Engine fehlt',
    fit: 'Passt nicht',
    loaded: 'Geladen',
    switchModel: 'Modell wechseln',
    placeholder: 'Modell wählen',
    search: 'Nach Name, Quant, Gedächtnis (Kontext) oder Engine suchen',
  },
} as const;

async function open(page: Page, route: string, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/${route}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const editor = (page: Page): Locator => page.locator('#role-editor');
const list = (page: Page): Locator => page.getByRole('listbox');
const options = (page: Page): Locator => page.getByRole('option');
/** The search field of the open list (it says the list is collapsed while it keeps nothing, so it is found by what it is). */
const search = (page: Page): Locator => page.locator('input[role="combobox"]');

/** The Roles page with the editor of a new role open; returns the field that opens the list. */
async function newRole(page: Page, lang: Lang, theme: Theme = 'dark'): Promise<Locator> {
  const words = WORDS[lang];
  await open(page, 'roles', `scenario=many-models&lang=${lang}`, theme);
  await page.getByRole('button', { name: words.addRole }).click();
  await expect(editor(page).getByRole('heading', { name: words.editorTitle })).toBeVisible();
  return editor(page).getByRole('combobox', { name: words.model });
}

/** The number the toggle says is behind it. */
async function behindToggle(page: Page, lang: Lang): Promise<number> {
  const label = await page.getByRole('switch').first().evaluate((node) => node.closest('label')?.textContent ?? '');
  const found = WORDS[lang].toggle.exec(label);
  if (found?.[1] === undefined) throw new Error(`no count in the toggle: ${label}`);
  return Number(found[1]);
}

/** How much of the list is scrolled away: the last row is below the fold until the list has been scrolled. */
function scrolled(listbox: Locator): Promise<number> {
  return listbox.evaluate((node) => node.scrollTop);
}

/** Changes rows of the catalog the daemon serves (by key), as the next dashboard it publishes. */
function patchRows(page: Page, patches: Record<string, Record<string, unknown>>): Promise<void> {
  return page.evaluate(async (changes) => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard(): Promise<{ models: { models: { key: string }[] } }>;
      push(event: unknown): void;
    };
    const dashboard = await api.dashboard();
    const rows = dashboard.models.models.map((row) => ({ ...row, ...(changes[row.key] ?? {}) }));
    api.push({ kind: 'dashboard', dashboard: { ...dashboard, models: { ...dashboard.models, models: rows } } });
  }, patches);
}

/** The fixture daemon answers a start only after `milliseconds`, as a real one does: the page stays as it was meanwhile. Records the models asked for. */
function slowStarts(page: Page, milliseconds: number): Promise<void> {
  return page.evaluate((delay) => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch(action: unknown): Promise<string> };
    const original = api.dispatch.bind(api);
    const asked: string[] = [];
    Reflect.set(window, 'startsAsked', asked);
    api.dispatch = async (action) => {
      const command: unknown = Reflect.get(action as object, 'command');
      const model: unknown = command === undefined ? undefined : Reflect.get(command as object, 'model');
      if (typeof model === 'string') {
        asked.push(model);
        await new Promise((resolve) => setTimeout(resolve, delay));
      }
      return original(action);
    };
  }, milliseconds);
}

/** The models the page asked the daemon to start since `slowStarts`, in order. */
function startsAsked(page: Page): Promise<string[]> {
  return page.evaluate(() => [...((Reflect.get(window, 'startsAsked') as string[] | undefined) ?? [])]);
}

/** Clicks the middle of `row` twice, 90 ms apart: a double click at the speed of a hand, while a list fades out. */
async function clickTwice(page: Page, row: Locator): Promise<void> {
  const box = await row.boundingBox();
  if (box === null) throw new Error('the row has no box');
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.click(x, y);
  await page.waitForTimeout(90);
  await page.mouse.click(x, y);
}

/** Whether `row` is inside the visible part of `listbox`. */
async function shownIn(listbox: Locator, row: Locator): Promise<boolean> {
  const outer = await listbox.boundingBox();
  const inner = await row.boundingBox();
  if (outer === null || inner === null) return false;
  return inner.y >= outer.y - 1 && inner.y + inner.height <= outer.y + outer.height + 1;
}

/** The name a row shows, without its facts and its mark. */
async function nameOf(row: Locator): Promise<string> {
  return (await row.locator('span.truncate').first().textContent()) ?? '';
}

test.describe('the list of the Roles editor', () => {
  test('is bounded by the window, scrolls to its last row, and the last row can be chosen', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    const field = await newRole(page, 'en');
    // The field says what it opens: a popover (a dialog) that holds the combobox.
    await expect(field).toHaveAttribute('aria-haspopup', 'dialog');
    await field.click();
    // The page behind a modal list is hidden from assistive technology, the field too: it is found by what it is.
    await expect(editor(page).locator('button[role="combobox"][aria-label="Model"]')).toHaveAttribute('aria-expanded', 'true');
    const box = list(page);
    await expect(box).toBeVisible();
    await settled(page);

    // The list ends inside the window, and what does not fit in it scrolls.
    const panel = await box.evaluate((node) => {
      const rect = node.getBoundingClientRect();
      return { bottom: rect.bottom, top: rect.top, client: node.clientHeight, scroll: node.scrollHeight, view: window.innerHeight };
    });
    expect(panel.bottom).toBeLessThanOrEqual(panel.view);
    expect(panel.top).toBeGreaterThanOrEqual(0);
    expect(panel.scroll).toBeGreaterThan(panel.client * 2);
    await page.screenshot({ path: shotPath('model-picker', 'model-picker', 'roles-open-dark-en') });

    // The wheel scrolls it.
    const before = await scrolled(box);
    await box.hover();
    await page.mouse.wheel(0, 600);
    await expect.poll(() => scrolled(box)).toBeGreaterThan(before);

    // The last row is reachable and takes a click.
    const count = await options(page).count();
    expect(count).toBeGreaterThan(60);
    const last = options(page).last();
    await last.scrollIntoViewIfNeeded();
    await expect(last).toBeInViewport();
    const name = (await last.locator('span.truncate').first().textContent()) ?? '';
    await last.click();
    await expect(list(page)).toHaveCount(0);
    await expect(field).toContainText(name);
    await expect(field).toBeFocused();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('lists only the rows that can start, and the others sit behind a toggle with their reason', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.click();
    await expect(list(page)).toBeVisible();

    const ready = await options(page).count();
    const behind = await behindToggle(page, 'en');
    expect(behind).toBeGreaterThan(0);
    // The toggle tells what the catalog holds beyond the list.
    expect(ready + behind).toBe(150);
    for (const reason of ['File missing', 'Engine missing', 'Does not fit']) {
      await expect(list(page).getByText(reason, { exact: true })).toHaveCount(0);
    }
    // The model that runs is marked, and it leads the list.
    await expect(options(page).first()).toContainText('Loaded');
    await expect(options(page).first()).toContainText('Aster 35B-A3B');
    // Every row that can start says so to a screen reader, and none of them is greyed out.
    await expect(options(page).first().locator('svg[data-glyph="ready"]')).toHaveCount(1);
    await expect(options(page).nth(1).locator('svg[data-glyph="stopped"]')).toHaveCount(1);
    await expect(list(page).locator('[aria-disabled="true"]')).toHaveCount(0);

    await page.getByRole('switch').click();
    await expect(options(page)).toHaveCount(150);
    await expect(list(page).getByText('File missing', { exact: true }).first()).toBeVisible();
    await expect(list(page).getByText('Engine missing', { exact: true }).first()).toBeVisible();
    await expect(list(page).getByText('Does not fit', { exact: true }).first()).toBeVisible();
    await expect(list(page).getByRole('group', { name: 'Not ready' })).toBeVisible();
    await expect(list(page).getByRole('group', { name: 'Ready to start' })).toBeVisible();
    // A row that cannot start has the dashed ring, not the one of a model that can.
    const rowOf = (word: string): Locator => options(page).filter({ hasText: word }).first();
    await rowOf('File missing').scrollIntoViewIfNeeded();
    await expect(rowOf('File missing').locator('svg[data-glyph="none"]')).toHaveCount(1);
    await settled(page);
    await page.screenshot({ path: shotPath('model-picker', 'model-picker', 'roles-not-ready-dark-en') });

    // Turning it off hides them again.
    await page.getByRole('switch').click();
    await expect(options(page)).toHaveCount(ready);
  });

  test('a search narrows the list by name, quant, context and engine, and says when nothing matches', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.click();
    const input = search(page);
    await expect(input).toBeFocused();
    const all = await options(page).count();

    await input.fill('llama');
    await expect(options(page).first()).toContainText('llama.cpp');
    const llama = await options(page).count();
    expect(llama).toBeGreaterThan(0);
    expect(llama).toBeLessThan(all);
    for (const text of await options(page).allTextContents()) expect(text).toContain('llama.cpp');
    await expect(page.getByText(`${String(llama)} models listed`)).toHaveCount(1);

    await input.fill('q4_k_m 128k');
    for (const text of await options(page).allTextContents()) {
      expect(text).toContain('Q4_K_M');
      expect(text).toContain('128K');
    }
    await input.fill('q4km');
    await expect(options(page).first()).toContainText('Q4_K_M');

    await input.fill('borealis');
    await expect(options(page)).toHaveCount(1);
    await expect(options(page).first()).toContainText('Borealis 27B');

    // Every vLLM row of this catalog has no engine: the search keeps none that can start, and says that rows wait behind the toggle.
    await input.fill('vllm');
    await expect(options(page)).toHaveCount(0);
    await expect(page.getByText('No model that is ready matches “vllm”.')).toBeVisible();
    expect(await behindToggle(page, 'en')).toBeGreaterThan(0);
    // The sentence is not inside a list: there is none to describe, and the page has no accessibility problem here.
    await expect(list(page)).toHaveCount(0);
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);

    await input.fill('no such model anywhere');
    await expect(options(page)).toHaveCount(0);
    await expect(page.getByText('No model matches “no such model anywhere”.')).toBeVisible();
    await expect(list(page)).toHaveCount(0);
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shotPath('model-picker', 'model-picker', 'roles-no-match-dark-en') });

    // The first Esc empties the search, the second closes the list and gives the focus back.
    await input.press('Escape');
    await expect(input).toHaveValue('');
    await expect(options(page)).toHaveCount(all);
    await input.press('Escape');
    await expect(list(page)).toHaveCount(0);
    await expect(field).toBeFocused();
  });

  test('a search among the rows behind the toggle counts them, and a row there is chosen with its reason', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.click();
    await search(page).fill('vllm');
    const readyVllm = await options(page).count();
    const behind = await behindToggle(page, 'en');
    expect(behind).toBeGreaterThan(0);

    await page.getByRole('switch').click();
    await expect(options(page)).toHaveCount(readyVllm + behind);
    const missing = options(page).filter({ hasText: 'Engine missing' }).first();
    await expect(missing).toBeVisible();
    const name = (await missing.locator('span.truncate').first().textContent()) ?? '';
    await missing.click();
    // A role may name a model whose engine is not set up yet: the field says why it cannot run.
    await expect(field).toContainText(name);
    await expect(field).toContainText('Engine missing');
  });

  test('the keys move over the rows, wrap at both ends, and choose one', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.focus();
    await field.press('ArrowDown');
    const input = search(page);
    await expect(input).toBeFocused();
    const active = async (): Promise<string> => (await input.getAttribute('aria-activedescendant')) ?? '';
    const idOf = async (at: number): Promise<string> => (await options(page).nth(at).getAttribute('id')) ?? '';
    // Nothing is chosen yet: the first row is the active one.
    expect(await active()).toBe(await idOf(0));
    // Up from the first row wraps to the last, which comes into view; down wraps back.
    await input.press('ArrowUp');
    const count = await options(page).count();
    expect(await active()).toBe(await idOf(count - 1));
    await expect(options(page).last()).toBeInViewport();
    await input.press('ArrowDown');
    expect(await active()).toBe(await idOf(0));
    await input.press('ArrowDown');
    await input.press('ArrowDown');
    expect(await active()).toBe(await idOf(2));
    await input.press('ArrowUp');
    await input.press('PageDown');
    expect(await active()).toBe(await idOf(9));
    await expect(options(page).nth(9)).toBeInViewport();
    const name = (await options(page).nth(9).locator('span.truncate').first().textContent()) ?? '';
    await input.press('Enter');
    await expect(list(page)).toHaveCount(0);
    await expect(field).toContainText(name);
    // The list opens on the row that is chosen.
    await field.press('ArrowDown');
    await expect(search(page)).toBeFocused();
    await expect(options(page).and(page.locator('[aria-selected="true"]'))).toContainText(name);
    expect(await active()).toBe((await options(page).and(page.locator('[aria-selected="true"]')).getAttribute('id')) ?? '');
  });

  test('the role is written with the model that was chosen', async ({ page }) => {
    const field = await newRole(page, 'en');
    await editor(page).getByLabel('Name').fill('planner');
    await field.click();
    await search(page).fill('borealis');
    await options(page).first().click();
    await expect(field).toContainText('Borealis 27B');
    await editor(page).getByRole('button', { name: 'Save' }).click();
    await expect(page.locator('[data-row="planner"]')).toContainText('Borealis 27B');
    expect(await calls(page)).toContain('dispatch set_role');
  });

  test('editing a role whose model cannot start keeps that model in the field and at the top, apart from the rows that can start', async ({ page }) => {
    await open(page, 'roles', 'scenario=many-models&lang=en');
    // The "swarm" role names a model the catalog serves; make the row of it one without files.
    await patchRows(page, { 'borealis-27b': { availability: 'missing', available: false, artifact_available: false, fit: null } });
    await page.locator('[data-row="swarm"]').getByRole('button', { name: 'swarm' }).first().click();
    const field = editor(page).getByRole('combobox', { name: 'Model' });
    await expect(field).toContainText('Borealis 27B');
    await expect(field).toContainText('File missing');
    await field.click();
    await expect(options(page).first()).toContainText('Borealis 27B');
    await expect(options(page).first()).toContainText('File missing');
    await expect(options(page).first()).toHaveAttribute('aria-selected', 'true');
    // With the toggle on, the heading "Ready to start" is over rows that can start, not over this one.
    await page.getByRole('switch').click();
    const readyGroup = list(page).getByRole('group', { name: 'Ready to start' });
    await expect(readyGroup).toBeVisible();
    // The row is in neither group: it leads the list, on its own.
    await expect(list(page).getByRole('group').locator('[data-key="borealis-27b"]')).toHaveCount(0);
    await expect(options(page).first()).toHaveAttribute('data-key', 'borealis-27b');
    await expect(options(page).first()).toContainText('File missing');
  });

  test('a double click is one choice: the row under the pointer while the list fades out is not taken', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.click();
    await search(page).fill('borealis');
    await expect(options(page)).toHaveCount(1);
    await clickTwice(page, options(page).first());
    await expect(list(page)).toHaveCount(0);
    await expect(field).toContainText('Borealis 27B');
    // The list opens clean the next time.
    await field.click();
    await expect(search(page)).toHaveValue('');
    expect(await options(page).count()).toBeGreaterThan(60);
  });

  test('the panel keeps its place and its size while a search narrows the list, and when it keeps nothing', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.click();
    await expect(list(page)).toBeVisible();
    await settled(page);
    // The field is near the foot of the window, so the panel opens above it. Narrowing it used to
    // place it again a frame later (and on the other side of the field): the row moved under the
    // pointer. Every frame after the keystroke must have the panel where it was.
    const trace = (query: string): Promise<string[]> =>
      page.evaluate(async (text) => {
        const input = document.querySelector<HTMLInputElement>('input[role="combobox"]');
        if (input === null) throw new Error('the search field is not there');
        const samples: string[] = [];
        const snap = (): void => {
          const box = document.querySelector('[data-radix-popper-content-wrapper]')?.getBoundingClientRect();
          const row = document.querySelector('[role="option"]')?.getBoundingClientRect();
          samples.push(`${String(box?.x)} ${String(box?.y)} ${String(box?.height)} row ${String(row?.y)}`);
        };
        snap();
        // The browser's own value setter, so that React sees the change as it sees typing.
        // eslint-disable-next-line @typescript-eslint/unbound-method
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
        setter?.call(input, text);
        input.dispatchEvent(new Event('input', { bubbles: true }));
        for (let frame = 0; frame < 8; frame += 1) {
          await new Promise((resolve) => requestAnimationFrame(resolve));
          snap();
        }
        await new Promise((resolve) => setTimeout(resolve, 300));
        snap();
        return samples;
      }, query);
    const narrowed = await trace('borealis');
    expect(new Set(narrowed.map((sample) => sample.replace(/ row .*/, ''))).size).toBe(1);
    // The one row that is left is where the first row was.
    expect(new Set(narrowed.map((sample) => sample.replace(/.* row /, ''))).size).toBe(1);
    const nothing = await trace('no such model anywhere');
    expect(new Set(nothing.map((sample) => sample.replace(/ row .*/, ''))).size).toBe(1);
    const back = await trace('');
    expect(new Set(back.map((sample) => sample.replace(/ row .*/, ''))).size).toBe(1);
    await expect(options(page).first()).toContainText('Loaded');
  });

  test('opens on the chosen row, also when it is far down the list, and Enter takes the row that is in view', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.click();
    const far = options(page).nth(85);
    await far.scrollIntoViewIfNeeded();
    const name = await nameOf(far);
    await far.click();
    await expect(field).toContainText(name);

    await field.click();
    const box = list(page);
    await expect(box).toBeVisible();
    await settled(page);
    const held = options(page).and(page.locator('[aria-selected="true"]'));
    await expect(held).toContainText(name);
    await expect(held).toBeInViewport();
    expect(await shownIn(box, held)).toBe(true);
    // The active row is the one in view, so a key and Enter choose what the person sees.
    expect(await search(page).getAttribute('aria-activedescendant')).toBe(await held.getAttribute('id'));
    await search(page).press('ArrowDown');
    const active = page.locator(`[id="${(await search(page).getAttribute('aria-activedescendant')) ?? ''}"]`);
    expect(await shownIn(box, active)).toBe(true);
    const nextName = await nameOf(active);
    expect(nextName).not.toBe(name);
    await search(page).press('Enter');
    await expect(list(page)).toHaveCount(0);
    await expect(field).toContainText(nextName);
  });

  test('a click on the toggle or on a row that cannot be chosen leaves the keys with the search field', async ({ page }) => {
    const field = await newRole(page, 'en');
    await field.click();
    await page.getByRole('switch').click();
    await expect(search(page)).toBeFocused();
    const before = await search(page).getAttribute('aria-activedescendant');
    await search(page).press('ArrowDown');
    expect(await search(page).getAttribute('aria-activedescendant')).not.toBe(before);
    await search(page).pressSequentially('aster');
    await expect(search(page)).toHaveValue('aster');
  });

  test('a model that runs on another machine is a model like any other to be assigned', async ({ page }) => {
    await open(page, 'roles', 'scenario=many-models&lang=en');
    await patchRows(page, { 'borealis-27b': { availability: 'remote' } });
    await page.getByRole('button', { name: 'Add role' }).click();
    await editor(page).getByRole('combobox', { name: 'Model' }).click();
    await search(page).fill('borealis');
    await expect(options(page)).toHaveCount(1);
    await expect(options(page).first()).not.toHaveAttribute('aria-disabled', 'true');
    await expect(options(page).first()).not.toContainText('Runs elsewhere');
  });
});

for (const theme of THEMES) {
  for (const lang of ['en', 'de'] as const) {
    test(`the open list in ${theme} and ${lang}: words, no overflow, clean, axe`, async ({ page, baseURL }) => {
      const words = WORDS[lang];
      const seen = await watch(page, baseURL ?? '');
      const field = await newRole(page, lang, theme);
      await expect(field).toContainText(words.placeholder);
      await field.click();
      await expect(list(page)).toBeVisible();
      await expect(search(page)).toHaveAttribute('placeholder', words.search);
      await expect(options(page).first()).toContainText(words.loaded);
      await expect(page.getByRole('switch')).toBeVisible();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('model-picker', 'model-picker', `roles-open-${theme}-${lang}`) });

      await page.getByRole('switch').click();
      const row = options(page).filter({ hasText: words.engine }).first();
      await row.scrollIntoViewIfNeeded();
      await expect(list(page).getByText(words.file, { exact: true }).first()).toBeVisible();
      await expect(list(page).getByText(words.fit, { exact: true }).first()).toBeVisible();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('model-picker', 'model-picker', `roles-not-ready-${theme}-${lang}`) });

      await search(page).fill('zzzz');
      await expect(page.getByText(words.noMatch)).toBeVisible();
      await expect(list(page)).toHaveCount(0);
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('model-picker', 'model-picker', `roles-no-match-${theme}-${lang}`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test.describe('the start page', () => {
  // On the start page the list opens on the model's name in the strip of the running model (Task FT3):
  // the row is found by the mark it carries, which no language changes.
  test("the model's name opens the list: the running model is marked, a row that cannot start is not chosen, a row that can is started", async ({ page }) => {
    await open(page, 'home', 'scenario=many-models&lang=en');
    await page.locator('[data-strip-name]').click();
    await expect(list(page)).toBeVisible();
    await expect(options(page).first()).toContainText('Loaded');
    await expect(options(page).first()).toHaveAttribute('aria-selected', 'true');
    await settled(page);
    await page.screenshot({ path: shotPath('model-picker', 'model-picker', 'home-open-dark-en') });

    // The rows behind the toggle are shown, and they cannot be chosen here.
    await page.getByRole('switch').click();
    const missing = options(page).filter({ hasText: 'File missing' }).first();
    await missing.scrollIntoViewIfNeeded();
    await expect(missing).toHaveAttribute('aria-disabled', 'true');
    await missing.click({ force: true });
    await expect(list(page)).toBeVisible();
    expect((await calls(page)).filter((call) => call.startsWith('dispatch control'))).toEqual([]);

    // A row that can start is chosen with the keys: the page starts it.
    await page.getByRole('switch').click();
    await search(page).fill('borealis');
    await search(page).press('Enter');
    await expect(list(page)).toHaveCount(0);
    await expect(page.getByRole('heading', { level: 1 })).toContainText('Borealis 27B');
  });

  test('a double click starts one model, the one that was clicked, while the daemon is slow to answer', async ({ page }) => {
    await open(page, 'home', 'scenario=many-models&lang=en');
    await slowStarts(page, 900);
    const button = page.locator('[data-strip-name]');
    await button.click();
    await search(page).fill('q5');
    const row = options(page).first();
    const key = (await row.getAttribute('data-key')) ?? '';
    expect(key).not.toBe('');
    await clickTwice(page, row);
    await expect(list(page)).toHaveCount(0);
    // The button says it is busy, and focus is on it; a second pick cannot be made while the start runs.
    await expect(button).toHaveAttribute('aria-busy', 'true');
    await expect(button).toBeFocused();
    await button.click();
    await expect(list(page)).toHaveCount(0);
    await expect.poll(() => startsAsked(page)).toEqual([key]);
    await expect(page.locator('h1')).not.toContainText('Aster 35B-A3B', { timeout: 10_000 });
    await page.waitForTimeout(1200);
    expect(await startsAsked(page)).toEqual([key]);
    expect((await calls(page)).filter((call) => call === 'dispatch control')).toHaveLength(1);
  });

  test('the spinner is on "Switch model", not on "Start model" of the model the page is about', async ({ page }) => {
    await open(page, 'home', 'scenario=stopped-by-user&lang=en');
    await slowStarts(page, 900);
    const start = page.getByRole('button', { name: /^Start model$/ });
    const switchModel = page.locator('[data-strip-name]');
    await switchModel.click();
    await search(page).fill('halo');
    await options(page).first().click();
    await expect(switchModel).toHaveAttribute('aria-busy', 'true');
    await expect(start).not.toHaveAttribute('aria-busy', 'true');
    await expect(start).toBeDisabled();
    await expect(switchModel).toBeFocused();
    await expect.poll(() => startsAsked(page)).toEqual(['halo-e4b']);
  });

  test('a click on a row that cannot be chosen leaves the keys with the search field', async ({ page }) => {
    await open(page, 'home', 'scenario=many-models&lang=en');
    await page.locator('[data-strip-name]').click();
    await page.getByRole('switch').click();
    await expect(search(page)).toBeFocused();
    const missing = options(page).filter({ hasText: 'File missing' }).first();
    await missing.scrollIntoViewIfNeeded();
    await missing.click({ force: true });
    await expect(search(page)).toBeFocused();
    await search(page).fill('borealis');
    await expect(options(page).first()).toContainText('Borealis 27B');
  });

  test('a model that does not fit can be chosen: the memory check opens, and focus returns to the button when it closes', async ({ page }) => {
    await open(page, 'home', 'scenario=ready&preflight=block&lang=en');
    const button = page.locator('[data-strip-name]');
    await button.click();
    await page.getByRole('switch').click();
    const fjord = options(page).filter({ hasText: 'Fjord 120B' });
    await expect(fjord).toContainText('Does not fit');
    await expect(fjord).not.toHaveAttribute('aria-disabled', 'true');
    await fjord.click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await expect(page.getByRole('dialog')).toContainText('Fjord 120B');
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(button).toBeFocused();
  });

  test('a model chosen on a stopped page goes through the same memory check, and focus returns to the button', async ({ page }) => {
    await open(page, 'home', 'scenario=stopped-by-user&preflight=block&lang=en');
    const button = page.locator('[data-strip-name]');
    await button.click();
    await search(page).fill('aster');
    await options(page).first().click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(button).toBeFocused();
  });

  test('a model that runs on another machine is listed behind the toggle, and cannot be started from here', async ({ page }) => {
    await open(page, 'home', 'scenario=many-models&lang=en');
    await patchRows(page, { 'borealis-27b': { availability: 'remote' } });
    await page.locator('[data-strip-name]').click();
    await search(page).fill('borealis');
    await expect(options(page)).toHaveCount(0);
    await page.getByRole('switch').click();
    const remote = list(page).locator('[data-key="borealis-27b"]');
    await expect(remote).toContainText('Runs elsewhere');
    await expect(remote).toHaveAttribute('aria-disabled', 'true');
  });

  test('is in German too, and its list is the same list', async ({ page }) => {
    await open(page, 'home', 'scenario=many-models&lang=de');
    await page.locator('[data-strip-name]').click();
    await expect(options(page).first()).toContainText('Geladen');
    await expect(page.getByRole('switch')).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('model-picker', 'model-picker', 'home-open-dark-de') });
    await search(page).fill('qwertz');
    await expect(page.getByText('Kein Modell passt zu „qwertz“.')).toBeVisible();
  });
});

test.describe('the approval sidecar', () => {
  test('its model is chosen from the same list', async ({ page }) => {
    await open(page, 'settings', 'scenario=ready&lang=en&mode=expert');
    // The catalog the fixture serves has no sidecar; this one names the Halo model.
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as {
        productSnapshot(): Promise<{ catalog: { settings: Record<string, unknown> } }>;
        push(event: unknown): void;
      };
      const snapshot = await api.productSnapshot();
      api.push({ kind: 'product', snapshot: { ...snapshot, catalog: { ...snapshot.catalog, settings: { ...snapshot.catalog.settings, approval_model: 'halo-e4b' } } } });
    });
    const row = page.locator('[data-setting="sidecar-model"]');
    const field = row.getByRole('combobox', { name: 'Model' });
    await field.scrollIntoViewIfNeeded();
    await expect(field).toContainText('Halo E4B');
    await field.click();
    // The row it holds is chosen in the list; a model whose engine is missing is not offered, and the toggle counts it.
    await expect(options(page).and(page.locator('[aria-selected="true"]'))).toContainText('Halo E4B');
    await expect(list(page).getByText('Engine missing', { exact: true })).toHaveCount(0);
    expect(await behindToggle(page, 'en')).toBe(3);
    await search(page).fill('borealis');
    const writes = (await calls(page)).filter((call) => call === 'dispatch save_settings').length;
    await options(page).first().click();
    await expect.poll(async () => (await calls(page)).filter((call) => call === 'dispatch save_settings').length).toBe(writes + 1);
    await expect(field).toContainText('Borealis 27B');
  });
});

test.describe('the approval sidecar double click', () => {
  test('is one write, of the model that was clicked', async ({ page }) => {
    await open(page, 'settings', 'scenario=ready&lang=en&mode=expert');
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as {
        productSnapshot(): Promise<{ catalog: { settings: Record<string, unknown> } }>;
        push(event: unknown): void;
      };
      const snapshot = await api.productSnapshot();
      api.push({ kind: 'product', snapshot: { ...snapshot, catalog: { ...snapshot.catalog, settings: { ...snapshot.catalog.settings, approval_model: 'halo-e4b' } } } });
    });
    const field = page.locator('[data-setting="sidecar-model"]').getByRole('combobox', { name: 'Model' });
    await field.scrollIntoViewIfNeeded();
    await field.click();
    await search(page).fill('borealis');
    const writes = (await calls(page)).filter((call) => call === 'dispatch save_settings').length;
    await clickTwice(page, options(page).first());
    await expect(field).toContainText('Borealis 27B');
    await page.waitForTimeout(600);
    expect((await calls(page)).filter((call) => call === 'dispatch save_settings').length).toBe(writes + 1);
  });
});

test.describe('inside a dialog and a sheet', () => {
  test('the list opens above the scrim of a dialog, scrolls with the wheel, and a choice leaves the dialog open', async ({ page }) => {
    await open(page, '__specimen', 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Open dialog' }).click();
    const dialog = page.getByRole('dialog').first();
    await expect(dialog).toBeVisible();
    const field = dialog.getByRole('combobox', { name: 'Model' });
    await field.scrollIntoViewIfNeeded();
    await field.click();
    const box = list(page);
    await expect(box).toBeVisible();
    await settled(page);

    // The list is the topmost thing under the pointer at its centre: above the dialog and its scrim.
    const top = await box.evaluate((node) => {
      const rect = node.getBoundingClientRect();
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
      return { inside: hit !== null && node.contains(hit), z: Number(getComputedStyle(node.closest('[data-radix-popper-content-wrapper]') ?? node).zIndex), bottom: rect.bottom, view: window.innerHeight };
    });
    expect(top.inside).toBe(true);
    expect(top.bottom).toBeLessThanOrEqual(top.view);
    await page.screenshot({ path: shotPath('model-picker', 'model-picker', 'dialog-open-dark-en') });

    // The dialog's scroll lock does not swallow the wheel of the list.
    const before = await scrolled(box);
    await box.hover();
    await page.mouse.wheel(0, 500);
    await expect.poll(() => scrolled(box)).toBeGreaterThan(before);

    await search(page).fill('sample model 07');
    await options(page).first().click();
    await expect(list(page)).toHaveCount(0);
    await expect(dialog).toBeVisible();
    await expect(field).toContainText('Sample model 07');
    // Esc closes the list first, the dialog next.
    await field.click();
    await expect(list(page)).toBeVisible();
    await search(page).press('Escape');
    await expect(list(page)).toHaveCount(0);
    await expect(dialog).toBeVisible();
  });

  test('the list opens above the scrim of a sheet', async ({ page }) => {
    await open(page, '__specimen', 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Open side panel' }).click();
    const sheet = page.getByRole('dialog').first();
    await expect(sheet).toBeVisible();
    await settled(page);
    const field = sheet.getByRole('combobox', { name: 'Model' });
    await field.scrollIntoViewIfNeeded();
    await field.click();
    const box = list(page);
    await expect(box).toBeVisible();
    await settled(page);
    const inside = await box.evaluate((node) => {
      const rect = node.getBoundingClientRect();
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
      return hit !== null && node.contains(hit);
    });
    expect(inside).toBe(true);
    await page.screenshot({ path: shotPath('model-picker', 'model-picker', 'sheet-open-dark-en') });
    const before = await scrolled(box);
    await box.hover();
    await page.mouse.wheel(0, 500);
    await expect.poll(() => scrolled(box)).toBeGreaterThan(before);
    await options(page).nth(3).click();
    await expect(list(page)).toHaveCount(0);
    await expect(sheet).toBeVisible();
  });
});

test.describe('a catalog of 150', () => {
  test('opens and filters at once', async ({ page }) => {
    const field = await newRole(page, 'en');
    // The time from the click to a list that is drawn, and from a key to its narrowed list, in the page's own clock.
    const opened = await field.evaluate(async (node) => {
      const started = performance.now();
      (node as HTMLElement).click();
      while (document.querySelector('[role="listbox"] [role="option"]') === null) await new Promise((resolve) => requestAnimationFrame(resolve));
      await new Promise((resolve) => requestAnimationFrame(resolve));
      return performance.now() - started;
    });
    test.info().annotations.push({ type: 'opened', description: `${opened.toFixed(0)} ms` });
    expect(opened).toBeLessThan(1500);
    const input = search(page);
    const filtered = await input.evaluate(async (node) => {
      const started = performance.now();
      // The browser's own value setter, so that React sees the change as it sees typing.
      // eslint-disable-next-line @typescript-eslint/unbound-method
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
      setter?.call(node, 'llama');
      node.dispatchEvent(new Event('input', { bubbles: true }));
      await new Promise((resolve) => requestAnimationFrame(resolve));
      await new Promise((resolve) => requestAnimationFrame(resolve));
      return performance.now() - started;
    });
    test.info().annotations.push({ type: 'filtered', description: `${filtered.toFixed(0)} ms` });
    expect(filtered).toBeLessThan(1000);
    await expect(options(page).first()).toContainText('llama');
  });
});
