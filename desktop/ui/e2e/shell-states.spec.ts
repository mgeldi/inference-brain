import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

import { calls, overflow, playScenario, push, ready, sentCalls, seriousViolations, settled, shellCall, shotPath, slowCalls, watch } from './helpers.ts';

// The app shell: the sidebar and its live-model card, the top bar, the banner for a daemon that
// does not answer, the palette, the menu, the keys, the toasts, the "Stopping" state, the pause
// contract and the first launch. Structure is asserted; screenshots go to
// target/desktop-shots/shell/ for the visual protocol (`pnpm compare`).

/** Opens the fixture page: `query` is the fixture's options, with an optional `#/route` at the end. */
async function open(page: Page, query: string, theme: 'dark' | 'light' = 'dark'): Promise<void> {
  const [options = '', route] = query.split('#');
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${options}&theme=${theme}${route === undefined ? '' : `#${route}`}`);
  await ready(page);
}

const html = (page: Page) => page.locator('html');
const sidebar = (page: Page) => page.getByRole('complementary');
const card = (page: Page) => sidebar(page).getByRole('link', { name: /^(Current model|Aktuelles Modell)/ });
const hash = (page: Page) => page.evaluate(() => window.location.hash);

test.describe('the sidebar', () => {
  test('lists Start and Models, then the Advanced group, with the model count and the current page marked', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const nav = sidebar(page).getByRole('navigation', { name: 'Sections' });

    const links = nav.getByRole('link');
    await expect(links).toHaveCount(7);
    for (const [index, name] of ['Start', 'Models 9', 'Roles', 'Engines', 'Activity', 'Energy', 'Settings'].entries()) {
      await expect(links.nth(index)).toHaveAccessibleName(name);
    }
    await expect(nav.getByText('Advanced')).toBeVisible();
    await expect(nav.getByRole('link', { name: 'Start' })).toHaveAttribute('aria-current', 'page');
    await expect(nav.getByRole('link', { name: 'Models' })).not.toHaveAttribute('aria-current', 'page');

    await nav.getByRole('link', { name: 'Engines' }).click();
    expect(await hash(page)).toBe('#/engines');
    await expect(nav.getByRole('link', { name: 'Engines' })).toHaveAttribute('aria-current', 'page');
    await expect(page.getByRole('navigation', { name: 'You are here' })).toHaveText('Engines');
  });

  test('shows the shortcut where the pointer or the focus is, and keeps it from the accessible name', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const models = sidebar(page).getByRole('link', { name: 'Models' });
    const shortcut = models.locator('kbd');

    await expect(shortcut).toHaveCSS('opacity', '0');
    await models.hover();
    await expect(shortcut).toHaveCSS('opacity', '1');
    await expect(shortcut).toHaveText('G M');
    await expect(models).toHaveAccessibleName('Models 9');
  });

  for (const [scenario, name, detail] of [
    ['ready', 'Swift 1.5 IQ3_S', 'Ready · GPU · :8081'],
    ['loading', 'Aster 35B-A3B', 'Loading · 50 %'],
    ['restoring', 'Aster 35B-A3B', 'Restoring memory'],
    ['sleeping', 'Aster 35B-A3B', 'Sleeping · memory saved'],
    ['lease', 'Aster 35B-A3B', 'GPU lent · render-job'],
    ['failed', 'Aster 35B-A3B', 'Failed · stopped unexpectedly'],
    ['stopped-by-user', 'Aster 35B-A3B', 'Stopped · on purpose'],
    ['notel', 'Cinder 27B', 'Ready · GPU · :8081'],
    ['daemon-gone', 'Background service', 'Not answering'],
  ] as const) {
    test(`the live card says ${scenario}: ${detail}`, async ({ page }) => {
      await open(page, `scenario=${scenario}&lang=en`);

      await expect(card(page)).toContainText(name);
      await expect(card(page)).toContainText(detail);
      await expect(card(page).locator('svg[data-glyph]')).toHaveCount(1);
    });
  }

  test('follows the daemon while the window is open, and is a link to Start', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en#/models');
    await expect(card(page)).toContainText('Ready');

    await playScenario(page, 'lease');
    await expect(card(page)).toContainText('GPU lent');
    await card(page).click();
    expect(await hash(page)).toBe('#/');
  });

  test('has the same words in German, and says "no model" before anything is set up', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de#/');
    await expect(card(page)).toContainText('Bereit · GPU · :8081');
    await expect(sidebar(page).getByRole('link', { name: 'Einstellungen' })).toBeVisible();

    await page.goto('/?scenario=empty&lang=en&theme=dark#/');
    await ready(page);
    await expect(card(page)).toContainText('No model');
    await expect(card(page)).toContainText('Not set up yet');

    // The review shot of the "none" state, in the language of the mockup: no redirect, because the address names a screen.
    await page.goto('/?scenario=empty&lang=de&theme=dark#/');
    await ready(page);
    await expect(card(page)).toContainText('Kein Modell');
    await expect(card(page)).toContainText('Noch nicht eingerichtet');
    await page.screenshot({ path: shotPath('shell', 'shell', 'none-dark-de') });
  });
});

test.describe('the rail (below 960 px)', () => {
  test('is 56 px wide with icons only, names in tooltips, and the card as its glyph', async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 520 });
    await open(page, 'scenario=ready&lang=en');
    const aside = sidebar(page);

    expect((await aside.boundingBox())?.width).toBeCloseTo(56, 0);
    const start = aside.getByRole('link', { name: 'Start' });
    await expect(start).toBeVisible();
    expect((await start.boundingBox())?.width).toBeCloseTo(40, 0);
    await expect(aside.getByText('Advanced')).toBeHidden();
    await expect(card(page)).toHaveAccessibleName(/Swift 1.5 IQ3_S Ready/);

    await start.hover();
    await expect(page.getByRole('tooltip')).toHaveText('Start');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('shell', 'shell', 'rail-dark-en') });
  });
});

test.describe('the banner', () => {
  test('daemon_gone_scenario_shows_the_banner_and_recovery_action', async ({ page }) => {
    await open(page, 'scenario=daemon-gone&lang=en');
    const banner = page.getByRole('region', { name: 'The background service (daemon) is not answering' });

    await expect(banner).toBeVisible();
    await expect(banner).toContainText('Nothing can be read or changed until it answers again');
    await expect(banner.getByRole('button', { name: 'Try again' })).toBeEnabled();
    await expect(page.getByRole('alert').filter({ hasText: 'Background service: Not answering' })).toHaveCount(0);

    await banner.getByRole('button', { name: 'Try again' }).click();
    await expect(banner).toContainText('Still not answering.');

    await banner.getByRole('button', { name: 'Open logs' }).click();
    expect(await calls(page)).toContain('shell.openLogs');
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('shell', 'shell', 'banner-dark-en') });
  });

  test('goes away by itself when the daemon is back, and says "reconnecting" for a late one', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const lost = page.getByRole('region', { name: 'Lost contact with the background service' });
    await expect(lost).toBeHidden();

    await push(page, { kind: 'connection', state: 'lost' });
    await expect(lost).toBeVisible();
    await expect(lost.getByRole('button', { name: 'Try again' })).toHaveCount(0);
    await expect(card(page)).toContainText('Swift 1.5 IQ3_S');
    await expect(card(page)).toContainText('Reconnecting');

    await push(page, { kind: 'connection', state: 'connected' });
    await expect(lost).toBeHidden();
    await expect(card(page)).toContainText('Ready');
  });

  test('stopped_by_user_scenario_says_so', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&lang=en');

    await expect(card(page)).toContainText('Stopped · on purpose');
    await expect(card(page).locator('svg[data-glyph="stopped"]')).toHaveCount(1);
    // The daemon answers: nothing is wrong with it, so there is no banner.
    await expect(page.getByRole('region', { name: /background service/ })).toHaveCount(0);
  });

  test('is worded in German', async ({ page }) => {
    await open(page, 'scenario=daemon-gone&lang=de');

    await expect(page.getByRole('region', { name: 'Der Hintergrunddienst (Daemon) antwortet nicht' })).toContainText(
      'Dieses Fenster aktualisiert sich von selbst',
    );
    await expect(card(page)).toContainText('Hintergrunddienst');
  });
});

test.describe('the palette', () => {
  test('palette_opens_with_ctrl_k_navigates_and_returns_focus', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const link = sidebar(page).getByRole('link', { name: 'Roles' });
    await link.focus();

    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Search models, pages and actions' });
    const input = dialog.getByRole('combobox');
    await expect(dialog).toBeVisible();
    await expect(input).toBeFocused();
    // 8 pages, 8 models, and the three actions of an empty palette: stop, add, copy the address
    await expect(dialog.getByRole('option')).toHaveCount(8 + 8 + 3);
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);

    await input.fill('models');
    await expect(dialog.getByRole('option')).toHaveText([/^Models/]);
    await expect(dialog.getByRole('option').first()).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('Enter');

    expect(await hash(page)).toBe('#/models');
    await expect(dialog).toBeHidden();
    await expect(link).toBeFocused();
  });

  test('opens from the field, moves with the arrows, opens a model, and Esc puts the focus back on the field', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const field = sidebar(page).getByRole('button', { name: 'Search models' });

    await field.click();
    const dialog = page.getByRole('dialog', { name: 'Search models, pages and actions' });
    const input = dialog.getByRole('combobox');
    const options = dialog.getByRole('option');
    await expect(options.first()).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('ArrowDown');
    await expect(options.nth(1)).toHaveAttribute('aria-selected', 'true');
    await expect(input).toHaveAttribute('aria-activedescendant', (await options.nth(1).getAttribute('id')) ?? '');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    await expect(options.last()).toHaveAttribute('aria-selected', 'true');

    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(field).toBeFocused();

    await field.click();
    await page.getByRole('combobox').fill('borealis');
    await page.keyboard.press('Enter');
    expect(await hash(page)).toBe('#/models/borealis-27b');
    await expect(page.getByRole('navigation', { name: 'You are here' })).toHaveText(/Models\/Borealis 27B/);
  });

  test('finds by name, key, engine and quant, and says so when there is nothing', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog');
    const input = dialog.getByRole('combobox');

    await input.fill('Q4_K_M');
    await expect(dialog.getByRole('option')).toContainText(['Borealis 27B']);

    await input.fill('nonesuch');
    await expect(dialog.getByRole('option')).toHaveCount(0);
    await expect(dialog).toContainText('Nothing matches “nonesuch”.');
    await expect(dialog.getByRole('status')).toHaveText('0 results');
  });

  test('leads back to the recommendation after the first setup, from the palette and from Models (WIN-170)', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de');
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('combobox').fill('Einricht');
    await expect(dialog.getByRole('option')).toHaveText([/^Empfehlung für diesen PC/]);
    await page.keyboard.press('Enter');
    expect(await hash(page)).toBe('#/wizard');
    await expect(page.getByRole('navigation', { name: 'Schritte der Einrichtung' }).locator('[aria-current="step"]')).toContainText('Empfehlung');

    await page.evaluate(() => {
      window.location.hash = '#/models';
    });
    await page.locator('[data-slot="open-recommendation"]').click();
    expect(await hash(page)).toBe('#/wizard');
    await expect(page.getByRole('navigation', { name: 'Schritte der Einrichtung' }).locator('[aria-current="step"]')).toContainText('Empfehlung');
  });

  test('keeps a long catalog short and lists no models while the daemon is gone', async ({ page }) => {
    await open(page, 'scenario=many-models&lang=en');
    await page.keyboard.press('Control+k');
    await expect(page.getByRole('dialog').getByRole('option')).toHaveCount(8 + 8 + 3);
    // the models the empty palette leaves out are said, not hidden (WIN-230)
    await expect(page.getByRole('dialog')).toContainText(/more models: type to find them/);
    await page.getByRole('combobox').fill('qq');
    expect(await page.getByRole('dialog').getByRole('option').count()).toBeLessThanOrEqual(8 + 40 + 40);
    await page.keyboard.press('Escape');

    await open(page, 'scenario=daemon-gone&lang=en');
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog');
    // the pages, and the one action that needs no service: add a model
    await expect(dialog.getByRole('option')).toHaveCount(8 + 1);
    await expect(dialog).toContainText('Models are not listed while the background service is not answering.');
  });

  test('finds the main actions and runs them through the window’s own functions (WIN-230)', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Search models, pages and actions' });
    const input = dialog.getByRole('combobox');

    await input.fill('port');
    await expect(dialog.getByRole('option').first()).toContainText('Settings: Gateway');
    await input.fill('theme');
    await expect(dialog.getByRole('option')).toHaveText([/Settings: Appearance/]);
    await page.keyboard.press('Enter');
    await expect(dialog).toBeHidden();
    expect(await hash(page)).toBe('#/settings');

    await page.keyboard.press('Control+k');
    await page.getByRole('dialog').getByRole('combobox').fill('add model');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog', { name: 'Add a model' })).toBeVisible();
    expect(await hash(page)).toBe('#/models');
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog', { name: 'Add a model' })).toBeHidden();

    await slowCalls(page, 0);
    await page.keyboard.press('Control+k');
    await page.getByRole('dialog').getByRole('combobox').fill('stop');
    await expect(page.getByRole('dialog').getByRole('option').first()).toContainText(/^Stop /);
    await page.keyboard.press('Enter');
    await expect.poll(async () => JSON.stringify(await sentCalls(page))).toContain('"unload"');
  });

  test('finds the actions in German', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de');
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Modelle, Seiten und Aktionen suchen' });
    await dialog.getByRole('combobox').fill('Modell hinzu');
    await expect(dialog.getByRole('option').first()).toContainText('Modell hinzufügen');
    await dialog.getByRole('combobox').fill('Schlüssel');
    await expect(dialog.getByRole('option').first()).toContainText('Einstellungen: Verbindung');
  });

  test('is worded in German and stays inside a small window', async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 520 });
    await open(page, 'scenario=ready&lang=de');
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Modelle, Seiten und Aktionen suchen' });

    await expect(dialog.getByRole('group', { name: 'Gehe zu' })).toBeVisible();
    await expect(dialog).toContainText('Eingabe');
    const box = await dialog.boundingBox();
    expect(box?.x).toBeGreaterThanOrEqual(0);
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(800);
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(520);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });

  for (const theme of ['dark', 'light'] as const) {
    for (const lang of ['en', 'de', 'xx'] as const) {
      test(`draws in ${theme} and ${lang}`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await open(page, `scenario=ready&lang=${lang}`, theme);
        await page.keyboard.press('Control+k');
        await page.getByRole('combobox').fill(lang === 'de' ? 'mo' : '');
        await page.getByRole('dialog').waitFor();
        await settled(page);
        await page.screenshot({ path: shotPath('shell', 'shell', `palette-${theme}-${lang}`) });

        await settled(page);

        expect(await seriousViolations(page)).toEqual([]);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(seen.problems).toEqual([]);
      });
    }
  }
});

test.describe('keys', () => {
  test('g_h_g_m_chords', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en#/roles');

    await page.keyboard.press('g');
    await page.keyboard.press('m');
    expect(await hash(page)).toBe('#/models');
    await page.keyboard.press('g');
    await page.keyboard.press('h');
    expect(await hash(page)).toBe('#/');
  });

  test('a chord waits for neither a field, a menu nor a modifier', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en#/roles');

    await page.keyboard.press('Control+k');
    await page.getByRole('combobox').pressSequentially('gm');
    await expect(page.getByRole('combobox')).toHaveValue('gm');
    expect(await hash(page)).toBe('#/roles');
    await page.keyboard.press('Escape');

    await page.keyboard.press('g');
    await page.keyboard.press('Control+m');
    await page.keyboard.press('x');
    await page.keyboard.press('m');
    expect(await hash(page)).toBe('#/roles');
  });

  test('Tab reaches the skip link, the menu, the search, the pages, the meter, the card and the theme, in that order', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const order = [
      'Skip to content',
      'Inference Brain',
      'Search models',
      'Start',
      'Models 9',
      'Roles',
      'Engines',
      'Activity',
      'Energy',
      'Settings',
      /^Memory: GPU/,
      /^Current model: Swift 1.5 IQ3_S/,
      'Switch to the light theme',
    ];

    for (const name of order) {
      await page.keyboard.press('Tab');
      await expect(page.locator(':focus')).toHaveAccessibleName(name);
    }
  });

  test('the skip link moves the focus to the page', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    await page.keyboard.press('Tab');
    await expect(page.getByRole('link', { name: 'Skip to content' })).toBeVisible();
    await page.keyboard.press('Enter');

    await expect(page.getByRole('main')).toBeFocused();
  });
});

test.describe('the workspace menu', () => {
  test('changes the theme, the contrast, the language and the detail level, and keeps them with the shell', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const pick = async (group: string, choice: string, menu = 'Inference Brain') => {
      await page.getByRole('button', { name: menu, exact: true }).click();
      await page.getByRole('menuitem', { name: new RegExp(`^${group}`) }).click();
      await page.getByRole('menuitemradio', { name: choice }).click();
    };

    await pick('Theme', 'Light');
    await expect(html(page)).toHaveAttribute('data-theme', 'light');
    await pick('Contrast', 'Higher');
    await expect(html(page)).toHaveAttribute('data-contrast', 'more');
    await pick('Detail level', 'Expert');
    expect(await calls(page)).toEqual(expect.arrayContaining(['prefs.set']));
    await pick('Language', 'Deutsch');
    await expect(html(page)).toHaveAttribute('lang', 'de');
    await expect(sidebar(page).getByRole('link', { name: 'Modelle' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Inference Brain', exact: true })).toBeFocused();

    const saved = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as { prefs: { get(): Promise<unknown> } }).prefs.get());
    expect(saved).toMatchObject({ theme: 'light', contrast: 'high', language: 'de', mode: 'expert' });
  });

  test('has the commands of the window, and a quit starts the "Stopping" state', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Inference Brain', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Open logs' }).click();
    await page.getByRole('button', { name: 'Inference Brain', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Open terminal dashboard' }).click();
    await page.getByRole('button', { name: 'Inference Brain', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Hide window' }).click();

    expect(await calls(page)).toEqual(expect.arrayContaining(['shell.openLogs', 'shell.openTerminalDashboard', 'shell.hide']));
    await page.getByRole('button', { name: 'Inference Brain', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Quit Inference Brain' }).click();
    await expect(page.getByRole('dialog', { name: 'Stopping Inference Brain' })).toBeVisible();
  });

  test('draws open in both themes', async ({ page }) => {
    for (const theme of ['dark', 'light'] as const) {
      await open(page, 'scenario=ready&lang=en', theme);
      await page.getByRole('button', { name: 'Inference Brain', exact: true }).click();
      await page.getByRole('menuitem', { name: /^Language/ }).hover();
      await expect(page.getByRole('menuitemradio', { name: 'Deutsch' })).toBeVisible();
      await settled(page);
      await page.screenshot({ path: shotPath('shell', 'shell', `menu-${theme}-en`) });
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
    }
  });

  test('the theme button of the sidebar switches the other way and remembers it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const toggle = sidebar(page).getByRole('button', { name: 'Switch to the light theme' });

    await toggle.click();
    await expect(html(page)).toHaveAttribute('data-theme', 'light');
    await expect(sidebar(page).getByRole('button', { name: 'Switch to the dark theme' })).toBeVisible();
    expect(await page.evaluate(() => window.localStorage.getItem('ib-theme-hint'))).toBe('light');
  });
});

test.describe('toasts and announcements', () => {
  test('a notice becomes a toast with the model by name, and can be dismissed', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    await push(page, { kind: 'notice', notice: { kind: 'model_reloaded', model: 'aster-35b-a3b' } });
    await push(page, { kind: 'notice', notice: { kind: 'token_regenerated' } });
    const toasts = page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');
    await expect(toasts).toHaveCount(2);
    // The newest is on top: the DOM keeps the order they came in, the stack is turned over.
    await expect(toasts.first()).toContainText('Aster 35B-A3B is loaded again');
    await expect(toasts.nth(1)).toContainText('A new key is stored');
    await expect(toasts.nth(1)).toContainText('Restart the background service so that it uses the new key.');
    expect(((await toasts.nth(1).boundingBox())?.y ?? 0)).toBeLessThan((await toasts.first().boundingBox())?.y ?? 0);
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('shell', 'shell', 'toasts-dark-en') });

    await toasts.nth(1).getByRole('button', { name: 'Dismiss' }).click();
    await expect(toasts).toHaveCount(1);
    await expect(toasts).toContainText('Aster 35B-A3B is loaded again');
  });

  test('keeps a warning until it is dismissed, and says nothing for a failed poll', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    await push(page, { kind: 'notice', notice: { kind: 'model_stopped_from_outside', model: 'aster-35b-a3b' } });
    await push(page, { kind: 'notice', notice: { kind: 'poll_failed', message: 'x' } });
    const toasts = page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');
    await expect(toasts).toHaveCount(1);
    await page.waitForTimeout(5600);
    await expect(toasts).toHaveCount(1);
  });

  test('shows at most three, newest on top', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    for (const model of ['aster-35b-a3b', 'borealis-27b', 'cinder-27b-awq', 'unknown-model']) {
      await push(page, { kind: 'notice', notice: { kind: 'model_stopped_from_outside', model } });
    }
    const toasts = page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');

    await expect(toasts).toHaveCount(3);
    await expect(toasts.last()).toContainText('unknown-model stopped unexpectedly and remains stopped');
    await expect(toasts.filter({ hasText: 'Aster 35B-A3B was stopped' })).toHaveCount(0);
  });

  test('tells a payload it could not read once, without saying what was in it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    await push(page, { kind: 'invalid', source: 'ib://dashboard', detail: 'status.secret_key' });
    await push(page, { kind: 'invalid', source: 'ib://dashboard', detail: 'status.other' });
    const toasts = page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');

    await expect(toasts).toHaveCount(1);
    await expect(toasts).toContainText('Received data could not be read');
    await expect(toasts).toContainText('ib://dashboard');
    await expect(toasts).not.toContainText('secret_key');
  });

  test('says a change of page and a change of state in the live regions', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const polite = page.getByRole('status').filter({ hasText: /./ });

    await sidebar(page).getByRole('link', { name: 'Activity' }).click();
    await expect(polite.first()).toHaveText(/^Activity/);

    await playScenario(page, 'failed');
    await expect(page.getByRole('alert').filter({ hasText: 'Aster 35B-A3B: Failed' })).toHaveCount(1);
    await playScenario(page, 'sleeping');
    await expect(polite.last()).toHaveText(/Aster 35B-A3B: Sleeping/);
  });
});

test.describe('the "Stopping" state', () => {
  test('counts the seconds, cannot be closed, and has one way out: force stop', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await shellCall(page, 'quit');
    const dialog = page.getByRole('dialog', { name: 'Stopping Inference Brain' });

    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('Stopping for 0 s');
    await push(page, { kind: 'quit-progress', elapsedS: 75 });
    await expect(dialog).toContainText('Stopping for 1 min 15 s');
    await page.keyboard.press('Escape');
    await expect(dialog).toBeVisible();
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('shell', 'shell', 'stopping-dark-en') });

    await dialog.getByRole('button', { name: 'Force stop' }).click();
    expect(await calls(page)).toContain('shell.forceQuit');
  });
});

test.describe('the pause contract', () => {
  test('the shell hiding the window sets data-window, and showing it takes it away', async ({ page }) => {
    await open(page, 'scenario=loading&lang=en');
    await expect(html(page)).not.toHaveAttribute('data-window', /./);

    await shellCall(page, 'hide');
    await expect(html(page)).toHaveAttribute('data-window', 'hidden');
    const state = await card(page).locator('svg[data-glyph]').evaluate((glyph) => getComputedStyle(glyph).animationPlayState);
    expect(state).toBe('paused');

    await push(page, { kind: 'window', state: { visible: true, focused: true } });
    await expect(html(page)).not.toHaveAttribute('data-window', /./);
    expect(await card(page).locator('svg[data-glyph]').evaluate((glyph) => getComputedStyle(glyph).animationPlayState)).toBe('running');
  });

  test('reduced motion stops the turning glyph', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await open(page, 'scenario=loading&lang=en');

    const duration = await card(page)
      .locator('svg[data-glyph]')
      .evaluate((glyph) => Number.parseFloat(getComputedStyle(glyph).animationDuration));
    expect(duration).toBeLessThan(0.001);
  });
});

test.describe('the first launch', () => {
  test('first_run_redirects_to_the_wizard_when_not_set_up', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=empty&lang=en&theme=dark');
    await ready(page);

    await expect(page).toHaveURL(/#\/wizard$/);
    await expect(sidebar(page)).toHaveCount(0);
    await expect(page.getByRole('navigation', { name: 'You are here' })).toContainText('Setup');
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);

    await page.getByRole('button', { name: 'Set up later' }).click();
    await expect(page).toHaveURL(/#\/$/);
    expect(await calls(page)).toContain('prefs.set');
    await expect(card(page)).toContainText('No model');
  });

  test('stays on a screen the window was opened at, on a set-up install, and after the wizard was put off', async ({ page }) => {
    await page.goto('/?scenario=empty&lang=en&theme=dark#/engines');
    await ready(page);
    await expect(page).toHaveURL(/#\/engines$/);

    await page.goto('/?scenario=ready&lang=en&theme=dark');
    await ready(page);
    await expect(page).not.toHaveURL(/wizard/);
  });
});

test.describe('the error boundary', () => {
  test('keeps the sidebar and offers the way out when a page fails, and tries again on the next page', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en#/__crash');
    const alert = page.getByRole('alert').filter({ hasText: 'This page ran into a problem' });

    await expect(alert).toBeVisible();
    await expect(alert.getByRole('button', { name: 'Reload page' })).toBeVisible();
    await alert.getByRole('button', { name: 'Open logs' }).click();
    expect(await calls(page)).toContain('shell.openLogs');
    await expect(sidebar(page)).toBeVisible();

    await sidebar(page).getByRole('link', { name: 'Models' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Models' })).toBeVisible();
    await expect(alert).toHaveCount(0);
  });
});

test.describe('the shell at the sizes that matter', () => {
  test('has no accessibility violation open or closed, in the sizes and languages of the review', async ({ page }) => {
    for (const [width, height] of [[1440, 900], [800, 520]] as const) {
      await page.setViewportSize({ width, height });
      await open(page, 'scenario=ready&lang=de');
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations.filter((violation) => violation.impact === 'serious' || violation.impact === 'critical')).toEqual([]);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
    }
  });

  test('holds at 200 % zoom (720 x 450 CSS px at twice the density)', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2 });
    const page = await context.newPage();
    await open(page, 'scenario=ready&lang=en');

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('shell', 'shell', 'zoom200-dark-en') });
    await context.close();
  });
});
