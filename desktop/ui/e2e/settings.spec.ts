import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, push, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Settings: the sections, the controls that write, the ones that cannot yet, the key's door, the
// diagnostic package and the Expert sections. Structure is asserted; screenshots go to
// target/desktop-shots/settings/ for the visual protocol (`pnpm compare settings ready dark`).

const TOKEN = /ib_test_[0-9a-f]{32}/;
const CANARY = 'ib_test_canary_credential_value_0001';

type Theme = 'dark' | 'light';

/**
 * The settings the Expert sections show: a sidecar and two hooks. They are not in the scenario
 * files (a scenario carries no address), so the spec says them the way the shell would.
 */
const EXTRA_SETTINGS = {
  default_preset: 'balanced',
  prompt_cache: true,
  approval_model: 'halo-e4b',
  approval_preset: 'balanced',
  approval_port: 8091,
  pre_start_hooks: [
    { name: 'voice-assistant', url: 'http://127.0.0.1:8765/api/gpu/release', timeout_ms: 5000, skip_models: [] },
    { name: 'image-unload', url: 'http://127.0.0.1:8188/free', timeout_ms: 15_000, skip_models: [] },
  ],
};

test('the page opens before the shell has told of the product, and fills in when it does', async ({ page }) => {
  await page.addInitScript(() => {
    interface Late {
      productSnapshot: () => Promise<unknown>;
      subscribe: (listener: (event: { kind: string }) => void) => () => void;
    }
    let api: Late;
    Object.defineProperty(window, 'ibFixture', {
      configurable: true,
      get: () => api,
      set(value: Late) {
        api = value;
        const [snapshot, subscribe] = [value.productSnapshot.bind(value), value.subscribe.bind(value)];
        const told = new Promise((done) => setTimeout(done, 600));
        value.productSnapshot = () => told.then(() => snapshot());
        value.subscribe = (listener) => {
          let open = false;
          void told.then(() => { open = true; });
          return subscribe((event) => { if (open || event.kind !== 'product') listener(event); });
        };
      },
    });
  });
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.goto('/#/settings');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await page.waitForTimeout(900);
  await expect(page.getByText('This page ran into a problem')).toHaveCount(0);
  expect(errors).toEqual([]);
});

/** Opens Settings in the fixture: `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/settings`);
  await ready(page);
  await page.evaluate((extra) => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    return api.productSnapshot().then((snapshot) => {
      api.push({ kind: 'product', snapshot: { ...snapshot, catalog: { ...snapshot.catalog, settings: { ...snapshot.catalog.settings, ...extra } } } });
    });
  }, EXTRA_SETTINGS);
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
}

const row = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);

/** Where an element is on the page, in CSS pixels. */
async function box(locator: Locator): Promise<{ x: number; y: number; width: number; height: number }> {
  const found = await locator.boundingBox();
  if (found === null) throw new Error('the element has no box');
  return found;
}

interface Fixture {
  failNext(message: string): void;
  refuseNext(refusal: { words: string; how: 'rejection' | 'job'; shell?: string } | null): void;
  answerFolder(path: string | null): void;
  dashboard(): Promise<{ sampled_at_ms: number; events: { events: unknown[] } }>;
  productSnapshot(): Promise<{ catalog: { settings: Record<string, unknown> }; autostart_enabled: boolean }>;
  push(event: unknown): void;
}

/** The next change fails with these words. */
function failNext(page: Page, message: string): Promise<void> {
  return page.evaluate((words) => {
    (Reflect.get(window, 'ibFixture') as Fixture).failNext(words);
  }, message);
}

/** What the folder picker answers. */
function answerFolder(page: Page, path: string | null): Promise<void> {
  return page.evaluate((answer) => {
    (Reflect.get(window, 'ibFixture') as Fixture).answerFolder(answer);
  }, path);
}

/** Two answers of the hooks in the daemon's event log: one released, one that timed out. */
function addHookAnswers(page: Page): Promise<void> {
  return page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    const dashboard = await api.dashboard();
    const now = dashboard.sampled_at_ms;
    dashboard.events.events.push(
      {
        id: 90,
        timestamp_ms: now - 2 * 3_600_000,
        kind: 'pre_start_hook',
        severity: 'info',
        message: 'voice-assistant: HTTP 200 before starting aster-35b-a3b (switch)',
        model: 'aster-35b-a3b',
        pid: null,
        duration_ms: null,
      },
      {
        id: 91,
        timestamp_ms: now - 9 * 60_000,
        kind: 'pre_start_hook_failed',
        severity: 'warn',
        message: 'image-unload: no answer within 15000 ms; starting aster-35b-a3b anyway (switch)',
        model: 'aster-35b-a3b',
        pid: null,
        duration_ms: null,
      },
    );
    api.push({ kind: 'dashboard', dashboard });
  });
}

/** The text of the page as a person would read it, and what the page keeps in its storage. */
function visibleAndStored(page: Page): Promise<string> {
  return page.evaluate(() => `${document.body.innerText}\n${JSON.stringify(localStorage)}\n${JSON.stringify(sessionStorage)}`);
}

test.describe('the page', () => {
  test('has the sections of the simple view, in order, and a navigation that follows them', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    const nav = page.getByRole('navigation', { name: 'Settings sections' });
    const names = ['General', 'Appearance', 'Connection', 'Sleep and memory', 'GPU lending', 'Energy', 'Credentials', 'API', 'Diagnostics'];
    await expect(nav.getByRole('button')).toHaveText(names);
    await expect(nav.getByRole('button', { name: 'General' })).toHaveAttribute('aria-current', 'location');
    for (const name of names) await expect(page.getByRole('heading', { level: 2, name })).toBeVisible();

    await nav.getByRole('button', { name: 'Credentials' }).click();
    await expect(nav.getByRole('button', { name: 'Credentials' })).toHaveAttribute('aria-current', 'location');
    await expect(page.getByRole('heading', { level: 2, name: 'Credentials' })).toBeInViewport();
  });

  test('the head is one slim row: the title and the tabs share a line and the first section starts high', async ({ page }) => {
    for (const lang of ['en', 'de'] as const) {
      await open(page, `scenario=ready&lang=${lang}`);
      const title = await box(page.getByRole('heading', { level: 1 }));
      const tabs = await box(page.getByRole('tablist'));
      const first = await box(page.locator('#general-title'));
      // One row: the centers are within a pixel or two, the tabs sit at the right of the title.
      expect(Math.abs(title.y + title.height / 2 - (tabs.y + tabs.height / 2))).toBeLessThanOrEqual(2);
      expect(tabs.x).toBeGreaterThan(title.x + title.width);
      // The first block (it was at y = 188 below a three-row head at 1440 x 900) starts 40 px higher.
      expect(first.y).toBeLessThanOrEqual(150);
    }
  });

  test('says there is no catalog in one slim line right under the head, not in a block of its own', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    const note = page.getByText('There is no catalog yet');
    await expect(note).toBeVisible();
    const line = await box(note);
    const tabs = await box(page.getByRole('tablist'));
    const first = await box(page.locator('#general-title'));
    expect(line.height).toBeLessThanOrEqual(20);
    expect(line.y - (tabs.y + tabs.height)).toBeLessThanOrEqual(24);
    expect(first.y - (line.y + line.height)).toBeLessThanOrEqual(40);
  });

  test('expert_sections_appear_only_in_expert', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=simple');
    const nav = page.getByRole('navigation', { name: 'Settings sections' });

    await expect(nav.getByRole('button')).toHaveCount(9);
    for (const id of ['gateway', 'sidecar', 'hooks']) await expect(page.locator(`#${id}`)).toHaveCount(0);
    await expect(page.getByRole('tab', { name: 'Simple' })).toHaveAttribute('aria-selected', 'true');

    await page.getByRole('tab', { name: 'Expert' }).click();
    await expect(nav.getByRole('button')).toHaveCount(12);
    await expect(nav.getByText('Expert', { exact: true })).toBeVisible();
    for (const id of ['gateway', 'sidecar', 'hooks']) await expect(page.locator(`#${id}`)).toBeVisible();
    expect(await calls(page)).toContain('prefs.set');
    await expect(page.getByRole('tab', { name: 'Expert' })).toHaveAttribute('aria-selected', 'true');

    // The choice is the app's, so the workspace menu and the page agree.
    await page.getByRole('tab', { name: 'Simple' }).click();
    await expect(page.locator('#gateway')).toHaveCount(0);
  });

  test('the layout answers a narrow window with a strip of sections above the content', async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 520 });
    await open(page, 'scenario=ready&lang=en');
    const nav = page.getByRole('navigation', { name: 'Settings sections' });
    const first = await nav.getByRole('button', { name: 'General' }).boundingBox();
    const heading = await page.getByRole('heading', { level: 2, name: 'General' }).boundingBox();

    expect(first).not.toBeNull();
    expect(heading).not.toBeNull();
    expect((first?.y ?? 0) + (first?.height ?? 0)).toBeLessThanOrEqual(heading?.y ?? 0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });
});

test.describe('general', () => {
  test('autostart_toggle_calls_set_autostart_and_reflects_the_snapshot', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const toggle = page.getByRole('switch', { name: 'Start at login' });

    await expect(toggle).not.toBeChecked();
    await toggle.click();
    await expect(toggle).toBeChecked();
    expect(await calls(page)).toContain('dispatch set_autostart');

    // The snapshot holds it: a page that is left and opened again says the same.
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('link', { name: 'Models' }).click();
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('link', { name: 'Settings' }).click();
    await expect(page.getByRole('switch', { name: 'Start at login' })).toBeChecked();

    // A refusal puts the switch back and says why at the row.
    await failNext(page, 'The login entry could not be written.');
    await page.getByRole('switch', { name: 'Start at login' }).click();
    await expect(page.getByRole('switch', { name: 'Start at login' })).toBeChecked();
    await expect(row(page, 'general-autostart').getByText('Start at login could not be changed. Details are in the logs.')).toBeVisible();
  });

  for (const lang of ['en', 'de'] as const) {
    test(`autostart_says_why_it_is_not_on_${lang}`, async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}`);
      const toggle = row(page, 'general-autostart').getByRole('switch');
      const words = {
        foreign_entry: { en: 'An autostart entry that Inference Brain did not create is already there; it was left as it is.', de: 'Ein Autostart-Eintrag, den Inference Brain nicht angelegt hat, ist schon da; er wurde nicht verändert.' },
        build_folder: { en: 'Not set up: this copy runs from a build folder.', de: 'Nicht eingerichtet: Diese Kopie läuft aus einem Build-Ordner.' },
        disabled: { en: 'The desktop has switched the autostart entry off. Turn this on to write it again.', de: 'Der Desktop hat den Autostart-Eintrag ausgeschaltet. Zum erneuten Schreiben hier einschalten.' },
        missing: { en: 'The autostart entry is missing, or it starts a program that is gone. Turn this on to write it again.', de: 'Der Autostart-Eintrag fehlt oder startet ein Programm, das es nicht mehr gibt. Zum erneuten Schreiben hier einschalten.' },
      } as const;
      for (const [issue, text] of Object.entries(words)) {
        await page.evaluate((shown) => {
          const api = Reflect.get(window, 'ibFixture') as Fixture;
          return api.productSnapshot().then((snapshot) => {
            api.push({ kind: 'product', snapshot: { ...snapshot, autostart_enabled: false, autostart_issue: shown } });
          });
        }, issue);
        await expect(row(page, 'general-autostart').getByText(text[lang])).toBeVisible();
        await expect(toggle, `${issue}: not claimed as on`).not.toBeChecked();
      }
    });

    test(`a_refused_autostart_toggle_has_sentences_of_its_own_${lang}`, async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}`);
      const toggle = row(page, 'general-autostart').getByRole('switch');
      const sentences = {
        autostart_foreign_entry: { en: 'An autostart entry that Inference Brain did not create is already there; it was left as it is.', de: 'Ein Autostart-Eintrag, den Inference Brain nicht angelegt hat, ist schon da; er wurde nicht verändert.' },
        autostart_build_folder: { en: 'Not set up: this copy runs from a build folder.', de: 'Nicht eingerichtet: Diese Kopie läuft aus einem Build-Ordner.' },
      } as const;
      for (const [shell, text] of Object.entries(sentences)) {
        await page.evaluate((word) => {
          (Reflect.get(window, 'ibFixture') as Fixture).refuseNext({ words: 'The core says /a/file/name.desktop.', how: 'rejection', shell: word });
        }, shell);
        await toggle.click();
        await expect(row(page, 'general-autostart').getByText(text[lang])).toBeVisible();
        await expect(page.locator('body')).not.toContainText('/a/file/name');
        await expect(toggle).not.toBeChecked();
      }
    });
  }

  for (const lang of ['en', 'de'] as const) {
    test(`a_session_without_autostart_entries_says_so_and_shows_the_line_to_add_${lang}`, async ({ context, page }) => {
      await context.grantPermissions(['clipboard-read', 'clipboard-write']);
      await open(page, `scenario=ready&lang=${lang}&login=hyprland`);
      const general = row(page, 'general-autostart');
      const words = {
        en: { lead: 'This session does not run autostart entries.', body: 'Add this line to the Hyprland config so that Inference Brain starts at login. The switch still turns the start on and off.', copy: 'Copy line' },
        de: { lead: 'Diese Sitzung führt keine Autostart-Einträge aus.', body: 'Diese Zeile in die Hyprland-Konfiguration eintragen, damit Inference Brain beim Anmelden startet. Der Schalter schaltet den Start weiterhin ein und aus.', copy: 'Zeile kopieren' },
      } as const;
      const line = 'exec-once = /opt/inference-brain/bin/ib app --autostart';

      await expect(general.getByText(words[lang].lead)).toBeVisible();
      await expect(general.getByText(words[lang].body)).toBeVisible();
      await expect(general.getByText(line, { exact: true })).toBeVisible();
      // The line is whole on the page, not cut with an ellipsis, and the page does not scroll sideways.
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('settings', 'autostart-by-hand', `hyprland-${lang}`) });

      await general.getByRole('button', { name: words[lang].copy }).click();
      expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(line);
      // The switch is still the person's: it turns the entry on and off, and the line stays.
      await general.getByRole('switch').click();
      await expect(general.getByRole('switch')).toBeChecked();
      await expect(general.getByText(line, { exact: true })).toBeVisible();
    });
  }

  test('names the configuration of the compositor the line is for', async ({ page }) => {
    const cases = [
      ['hyprland_lua', 'the Hyprland Lua config', 'hl.exec_cmd("/opt/inference-brain/bin/ib app --autostart")'],
      ['sway', 'the Sway config', 'exec /opt/inference-brain/bin/ib app --autostart'],
      ['niri', 'the niri config', 'spawn-at-startup "/opt/inference-brain/bin/ib" "app" "--autostart"'],
      ['other', 'the startup list of the session', '/opt/inference-brain/bin/ib app --autostart'],
    ] as const;
    for (const [login, where, line] of cases) {
      await open(page, `scenario=ready&lang=en&login=${login}`);
      await expect(row(page, 'general-autostart').getByText(`Add this line to ${where} so that`)).toBeVisible();
      await expect(row(page, 'general-autostart').getByText(line, { exact: true })).toBeVisible();
    }
  });

  test('says nothing of the sort on a desktop that runs the entry', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(row(page, 'general-autostart').getByText('This session does not run autostart entries.')).toHaveCount(0);
    await expect(row(page, 'general-autostart').getByRole('button', { name: 'Copy line' })).toHaveCount(0);
  });

  test('the language and the look are the window\'s own preferences', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    await row(page, 'appearance-theme').getByRole('radio', { name: 'Light' }).click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
    await row(page, 'general-language').getByRole('combobox', { name: 'Language' }).click();
    await page.getByRole('option', { name: 'Deutsch' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Einstellungen' })).toBeVisible();
    expect(await calls(page)).toContain('prefs.set');
  });

  test('says what is not available yet, with the reason, and does not pretend to save it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    // The settings that have a write path now (load the last model, the price, the sleep policy) are in settings-write.spec.ts.
    await expect(row(page, 'lending-allowed').getByRole('button', { name: 'Allow an app …' })).toBeDisabled();
    await expect(row(page, 'lending-allowed').getByText('Not available yet:')).toBeVisible();
    await expect(row(page, 'connection-lan').getByRole('switch')).toBeDisabled();
    await expect(row(page, 'connection-lan')).toContainText('Set in the raw arguments of the model');
    // Whether a key is asked: the mode the daemon runs in, in plain words, and where it is changed.
    const auth = row(page, 'connection-auth');
    await expect(auth).toContainText('Key required');
    await expect(auth).toContainText('Yes. Every app sends the key with each request.');
    await expect(auth.getByRole('switch')).toBeDisabled();
    await expect(auth.getByRole('switch')).toBeChecked();
    await expect(auth).toContainText('Expert mode shows where it is set'); // simple mode: a sentence, the key in Expert mode
    for (const id of ['general-load-last', 'energy-price', 'sleep-idle', 'sleep-saved']) await expect(row(page, id).getByText('Not available yet:')).toHaveCount(0);
    expect((await calls(page)).filter((call) => call.startsWith('dispatch'))).toEqual([]);
  });
});

test.describe('connection and the key', () => {
  test('shows the address and copies it, and the key stays masked until it is asked for', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page, 'scenario=ready&lang=en');

    await expect(row(page, 'connection-address').getByText('http://127.0.0.1:8081/v1')).toBeVisible();
    await row(page, 'connection-address').getByRole('button', { name: 'Copy address' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('http://127.0.0.1:8081/v1');

    const key = page.getByRole('group', { name: 'Key for apps' });
    expect(await visibleAndStored(page)).not.toMatch(TOKEN);
    await key.getByRole('button', { name: 'Show key' }).click();
    await expect(key.getByText(TOKEN)).toBeVisible();
    expect(await calls(page)).toContain('token.reveal');

    await key.getByRole('button', { name: 'Hide key' }).click();
    await expect(key.getByText(TOKEN)).toHaveCount(0);
    await key.getByRole('button', { name: 'Copy key' }).click();
    expect(await calls(page)).toContain('token.copy');
    expect(await visibleAndStored(page)).not.toMatch(TOKEN);
    // The real key is copied by the shell; whatever the page puts on the clipboard is never it.
    expect(await page.evaluate(() => navigator.clipboard.readText())).not.toMatch(TOKEN);
  });

  test('regenerate_asks_first_and_never_displays_the_new_value', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    await page.getByRole('button', { name: 'Generate new …' }).click();
    const dialog = page.getByRole('dialog', { name: 'Generate a new key?' });
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('locked out');
    await expect(dialog).toContainText('at once');
    expect(await calls(page)).not.toContain('token.regenerate');

    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toHaveCount(0);
    expect(await calls(page)).not.toContain('token.regenerate');

    await page.getByRole('button', { name: 'Generate new …' }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Generate new key' }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(await calls(page)).toContain('token.regenerate');
    await expect(row(page, 'connection-key').getByText('A new key is stored.')).toBeVisible();
    // The daemon took the new key up; nothing asks for a restart.
    await expect(row(page, 'connection-key')).toContainText('uses the new key now');
    await expect(row(page, 'connection-key').getByRole('button', { name: 'Restart now' })).toHaveCount(0);
    expect(await calls(page)).not.toContain('token.reveal');
    expect(await visibleAndStored(page)).not.toMatch(TOKEN);
  });

  test('a lost daemon says unknown where it cannot know, and still lets the catalog be edited', async ({ page }) => {
    await open(page, 'scenario=daemon-gone&lang=en');

    await expect(row(page, 'connection-address')).toContainText('Unknown while the background service is not answering.');
    await expect(row(page, 'sleep-idle')).toContainText('Unknown while the background service is not answering.');
    await expect(page.getByRole('switch', { name: 'Save memory when switching' })).toBeEnabled();
  });
});

test.describe('sleep, lending and energy', () => {
  test('saves the memory switch into the catalog and shows the policy the daemon reports', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en');
    const save = page.getByRole('switch', { name: 'Save memory when switching' });

    await expect(save).toBeChecked();
    await save.click();
    await expect(save).not.toBeChecked();
    expect(await calls(page)).toContain('dispatch save_settings');
    await expect(row(page, 'sleep-idle').getByRole('switch', { name: 'Sleep when idle' })).toBeChecked();
    await expect(row(page, 'sleep-idle')).toContainText('after 10 min');
    await expect(row(page, 'sleep-saved').getByRole('spinbutton', { name: 'Most saved conversations' })).toHaveAttribute('aria-valuenow', '4');
    await expect(row(page, 'sleep-saved').getByRole('img', { name: /Saved conversations: .* of 64\.0 GB/ })).toBeVisible();
  });

  test('chooses a folder through the system picker and keeps it in the catalog', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');

    await expect(row(page, 'sleep-folder')).toContainText('Default location');
    await row(page, 'sleep-folder').getByRole('button', { name: 'Change …' }).click();
    await expect(row(page, 'sleep-folder')).toContainText('~/Documents');
    expect(await calls(page)).toContain('shell.pickFolder Choose a folder for saved conversations');

    await answerFolder(page, null);
    await row(page, 'sleep-folder').getByRole('button', { name: 'Change …' }).click();
    await expect(row(page, 'sleep-folder')).toContainText('~/Documents');
  });

  test('says who holds the GPU', async ({ page }) => {
    await open(page, 'scenario=lease&lang=en');
    await expect(row(page, 'lending-now')).toContainText('render-job');
    // The loan began ten minutes before the dashboard's sample: a duration, never the epoch.
    await expect(row(page, 'lending-now')).toContainText('for 10 min');

    await open(page, 'scenario=ready&lang=en');
    await expect(row(page, 'lending-now')).toContainText('Nothing is lent.');
  });
});

test.describe('credentials', () => {
  test('credentials_list_shows_names_never_values', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const hf = row(page, 'credential-huggingface-token');

    await expect(hf).toContainText('Hugging Face');
    await expect(hf).toContainText('huggingface-token');
    await expect(hf).toContainText('never shown here');

    await page.getByRole('button', { name: 'Add …' }).click();
    const dialog = page.getByRole('dialog', { name: 'Add a credential' });
    // The reserved name has its own door; an empty value is asked for; neither is sent.
    await dialog.getByLabel('Name').fill('gateway-token');
    await dialog.getByLabel('Value').fill(CANARY);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog.getByText(/belongs to the gateway key/)).toBeVisible();
    expect((await calls(page)).filter((call) => call === 'dispatch store_credential')).toEqual([]);

    await dialog.getByLabel('Name').fill('acme-registry');
    await expect(dialog.getByLabel('Value')).toHaveAttribute('type', 'password');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);
    expect(await calls(page)).toContain('dispatch store_credential');

    const added = row(page, 'credential-acme-registry');
    await expect(added).toContainText('acme-registry');
    await expect(added).toContainText('Saved in the system keyring.');
    expect(await visibleAndStored(page)).not.toContain(CANARY);
    expect(await page.content()).not.toContain(CANARY);

    await added.getByRole('button', { name: 'Remove …' }).click();
    await page.getByRole('dialog', { name: 'Remove acme-registry?' }).getByRole('button', { name: 'Remove' }).click();
    expect(await calls(page)).toContain('dispatch remove_credential');
    await expect(added).toContainText('Removed from the system keyring.');
  });

  test('a refused value is answered in the dialog and is not kept', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'credential-huggingface-token').getByRole('button', { name: 'Set value …' }).click();
    const dialog = page.getByRole('dialog', { name: 'Set huggingface-token' });
    await failNext(page, 'The keyring is locked.');
    await dialog.getByLabel('Value').fill(CANARY);
    await dialog.getByRole('button', { name: 'Save' }).click();

    await expect(dialog.getByText('The keyring is locked.')).toBeVisible();
    await expect(dialog.getByLabel('Value')).toHaveValue('');
    expect(await visibleAndStored(page)).not.toContain(CANARY);
  });
});

test.describe('diagnostics', () => {
  test('diagnostics_export_asks_for_a_destination_and_reports_the_path', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const card = row(page, 'diagnostics-package');

    // What is off at first, and what the choices warn about.
    await expect(card.getByRole('checkbox', { name: 'Include the logs' })).not.toBeChecked();
    await expect(card.getByRole('checkbox', { name: 'Include the request history' })).not.toBeChecked();
    await expect(card).toContainText('May contain secrets');
    await expect(card).toContainText('Redacted on a best-effort basis');
    await card.getByText('What the redaction does not cover').click();
    await expect(card.getByText('Text in a log, which a backend writes as it likes.')).toBeVisible();

    // A cancelled dialog writes nothing.
    await answerFolder(page, null);
    await card.getByRole('button', { name: 'Create package …' }).click();
    await expect.poll(() => calls(page)).toContain('shell.pickFolder Choose a folder for the diagnostic package');
    expect(await calls(page)).not.toContain('dispatch export_diagnostics');

    await answerFolder(page, '~/Documents');
    await card.getByRole('checkbox', { name: 'Include the logs' }).click();
    await card.getByRole('button', { name: 'Create package …' }).click();
    const done = card.getByRole('status');
    await expect(done).toContainText('Saved to');
    await expect(done).toContainText('~/Documents/inference-brain-diagnostics-');
    await expect(done).toContainText('.zip');
    await expect(done).toContainText('3.0 MB');
    await expect(done).toContainText('It includes the logs.');
    await expect(done).not.toContainText('request history');
    expect(await calls(page)).toContain('dispatch export_diagnostics');
    await expect(done.getByRole('button', { name: 'Copy path' })).toBeVisible();
  });

  test('says in the shell\'s words when the package could not be written', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const card = row(page, 'diagnostics-package');
    await failNext(page, 'The folder does not exist.');
    await card.getByRole('button', { name: 'Create package …' }).click();

    await expect(card.getByText('The folder does not exist.')).toBeVisible();
    await expect(card.getByRole('button', { name: 'Create package …' })).toBeEnabled();
  });
});

test.describe('expert', () => {
  test('restart_needed_settings_say_the_rule_as_text_and_badge_only_the_pending_change', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');

    for (const id of ['gateway-dwell', 'gateway-per-minute', 'gateway-max-body']) {
      // The rule of when the value applies stands in the row's text; the badge marks a change that
      // awaits it, so on load — before anyone changed anything — there is none.
      await expect(row(page, id).locator('[data-when-applies]')).toHaveText('It applies after the background service restarts.');
      await expect(row(page, id).getByText('Restart needed')).toHaveCount(0);
    }
    // A setting that applies at once does not claim otherwise.
    await expect(row(page, 'sleep-save').getByText('Restart needed')).toHaveCount(0);
    await expect(row(page, 'sidecar-port').getByText('Restart needed')).toHaveCount(0);
    await expect(row(page, 'gateway-port').getByText('Restart needed')).toHaveCount(0);
    // The port is the next-start row: its rule says a model start, not a restart.
    await expect(row(page, 'gateway-port').locator('[data-when-applies]')).toHaveText('It applies the next time a model starts.');

    // The daemon's defaults stand where the catalog says nothing.
    await expect(row(page, 'gateway-dwell').getByRole('textbox')).toHaveValue('30');
    await expect(row(page, 'gateway-per-minute').getByRole('textbox')).toHaveValue('6');
    await expect(row(page, 'gateway-max-body').getByRole('textbox')).toHaveValue('64');

    const body = row(page, 'gateway-max-body').getByRole('textbox');
    await body.fill('32');
    await body.press('Enter');
    await expect(row(page, 'gateway-max-body')).toContainText('Saved. It applies after the background service restarts.');
    // The change now awaits the restart: the badge stands on this row, and on no untouched one.
    await expect(row(page, 'gateway-max-body').getByText('Restart needed')).toBeVisible();
    await expect(row(page, 'gateway-dwell').getByText('Restart needed')).toHaveCount(0);
    await expect(body).toHaveValue('32');
    expect(await calls(page)).toContain('dispatch save_settings');
  });

  test('invalid_input_shows_an_inline_error_at_the_field', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');
    const port = row(page, 'gateway-port').getByRole('textbox');
    const writes = async (): Promise<number> => (await calls(page)).filter((call) => call === 'dispatch save_settings').length;

    await port.fill('80x');
    await port.press('Enter');
    await expect(port).toHaveAttribute('aria-invalid', 'true');
    await expect(row(page, 'gateway-port').getByText('Enter a whole number.')).toBeVisible();
    await expect(port).toHaveAccessibleDescription(/Enter a whole number\./);
    expect(await writes()).toBe(0);

    await port.fill('70000');
    await port.press('Tab');
    await expect(row(page, 'gateway-port').getByText('Use a number from 1 to 65535.')).toBeVisible();
    expect(await writes()).toBe(0);

    await port.press('Escape');
    await expect(port).toHaveValue('8081');
    await expect(row(page, 'gateway-port').getByText('Use a number from 1 to 65535.')).toHaveCount(0);

    const body = row(page, 'gateway-max-body').getByRole('textbox');
    await body.fill('0');
    await body.press('Enter');
    await expect(row(page, 'gateway-max-body').getByText('Use a number from 1 to 128.')).toBeVisible();

    // A value that is fine but that the shell refuses stays in the field with the shell's words.
    await failNext(page, 'The catalog is not the one the daemon runs on.');
    await body.fill('48');
    await body.press('Enter');
    await expect(row(page, 'gateway-max-body').getByText('The catalog is not the one the daemon runs on.')).toBeVisible();
    await expect(body).toHaveValue('48');
    await expect(body).toHaveAttribute('aria-invalid', 'true');
  });

  test('the sidecar is three catalog keys, and turning it on does not choose a model', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');

    await expect(row(page, 'sidecar-model').getByRole('combobox', { name: 'Model' })).toHaveText(/Halo E4B/);
    await expect(row(page, 'sidecar-preset').getByRole('textbox')).toHaveValue('balanced');
    await expect(row(page, 'sidecar-port').getByRole('textbox')).toHaveValue('8091');

    await row(page, 'sidecar-run').getByRole('switch').click();
    await expect(row(page, 'sidecar-model')).toHaveCount(0);
    await expect(row(page, 'sidecar-run').getByRole('switch')).not.toBeChecked();
    expect(await calls(page)).toContain('dispatch save_settings');

    await row(page, 'sidecar-run').getByRole('switch').click();
    await expect(row(page, 'sidecar-model').getByRole('combobox', { name: 'Model' })).toHaveText(/Choose a model/);
    const writes = (await calls(page)).filter((call) => call === 'dispatch save_settings').length;
    await row(page, 'sidecar-model').getByRole('combobox', { name: 'Model' }).click();
    await page.getByRole('option', { name: /Borealis 27B/ }).click();
    await expect.poll(async () => (await calls(page)).filter((call) => call === 'dispatch save_settings').length).toBe(writes + 1);

    const preset = row(page, 'sidecar-preset').getByRole('textbox');
    await preset.fill('not valid!');
    await preset.press('Enter');
    await expect(row(page, 'sidecar-preset').getByText('Use letters, digits, - _ and . only.')).toBeVisible();
  });

  test('hooks_show_the_last_answer_or_none', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');
    const table = page.getByRole('table', { name: 'Hooks before start' });

    await expect(table.getByRole('row', { name: /voice-assistant/ })).toContainText('5 s');
    await expect(table.getByRole('row', { name: /voice-assistant/ })).toContainText('None recently');
    await expect(table.getByRole('row', { name: /image-unload/ })).toContainText('None recently');

    await addHookAnswers(page);
    await expect(table.getByRole('row', { name: /voice-assistant/ })).toContainText('HTTP 200');
    await expect(table.getByRole('row', { name: /voice-assistant/ })).toContainText('2 h ago');
    await expect(table.getByRole('row', { name: /image-unload/ })).toContainText('Timed out');
    await expect(table.getByRole('row', { name: /image-unload/ })).toContainText('9 min ago');
    await expect(table.getByRole('row', { name: /image-unload/ })).toContainText('15 s');
  });

  test('adds, edits and removes a hook, and refuses what the daemon would refuse', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');
    await page.getByRole('button', { name: 'Add hook …' }).click();
    const dialog = page.getByRole('dialog', { name: 'Add a hook' });
    const writes = async (): Promise<number> => (await calls(page)).filter((call) => call === 'dispatch save_settings').length;

    await dialog.getByRole('button', { name: 'Save hook' }).click();
    await expect(dialog.getByText('Enter a name.')).toBeVisible();
    await expect(dialog.getByText('Enter an address.')).toBeVisible();

    await dialog.getByLabel('Name').fill('voice-assistant');
    await dialog.getByLabel('Address').fill('http://192.168.1.10:8765/free');
    await dialog.getByLabel('Models that never trigger it').fill('no-such-model');
    await dialog.getByRole('button', { name: 'Save hook' }).click();
    await expect(dialog.getByText('Another hook already has this name.')).toBeVisible();
    await expect(dialog.getByText('Only 127.0.0.1, localhost and [::1] are allowed.')).toBeVisible();
    await expect(dialog.getByText('Not a model of this catalog: no-such-model.')).toBeVisible();
    expect(await writes()).toBe(0);

    await dialog.getByLabel('Name').fill('lights-off');
    await dialog.getByLabel('Address').fill('http://localhost:9000/free');
    await dialog.getByLabel('Models that never trigger it').fill('halo-e4b');
    await dialog.getByLabel('Time limit (seconds)').fill('8');
    await dialog.getByRole('button', { name: 'Save hook' }).click();
    await expect(dialog).toHaveCount(0);
    const table = page.getByRole('table', { name: 'Hooks before start' });
    await expect(table.getByRole('row', { name: /lights-off/ })).toContainText('8 s');
    expect(await writes()).toBe(1);

    await table.getByRole('button', { name: 'Actions for lights-off' }).click();
    await page.getByRole('menuitem', { name: 'Edit …' }).click();
    const edit = page.getByRole('dialog', { name: 'Edit lights-off' });
    await expect(edit.getByLabel('Address')).toHaveValue('http://localhost:9000/free');
    await edit.getByLabel('Time limit (seconds)').fill('90');
    await edit.getByRole('button', { name: 'Save hook' }).click();
    await expect(edit.getByText('Use a number above 0 and up to 60.')).toBeVisible();
    await edit.getByRole('button', { name: 'Cancel' }).click();

    await table.getByRole('button', { name: 'Actions for lights-off' }).click();
    await page.getByRole('menuitem', { name: 'Remove …' }).click();
    await page.getByRole('dialog', { name: 'Remove lights-off?' }).getByRole('button', { name: 'Remove hook' }).click();
    await expect(table.getByRole('row', { name: /lights-off/ })).toHaveCount(0);
    expect(await writes()).toBe(2);
  });
});

test.describe('structure', () => {
  for (const [lang, viewport] of [
    ['en', { width: 1440, height: 900 }],
    ['de', { width: 1440, height: 900 }],
    ['xx', { width: 1440, height: 900 }],
    ['en', { width: 800, height: 520 }],
    ['de', { width: 800, height: 520 }],
    ['xx', { width: 800, height: 520 }],
  ] as const) {
    test(`has no horizontal overflow, console problem or foreign request in ${lang} at ${String(viewport.width)} x ${String(viewport.height)}`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await page.setViewportSize(viewport);
      await open(page, `scenario=ready&lang=${lang}&mode=expert`);
      await settled(page);

      expect(await overflow(page)).toBeLessThanOrEqual(0);
      // The scrolling area holds the page: nothing inside it is wider than it.
      const wide = await page.evaluate(() => {
        const main = document.getElementById('main');
        return main === null ? 0 : main.scrollWidth - main.clientWidth;
      });
      expect(wide).toBeLessThanOrEqual(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }

  for (const theme of ['dark', 'light'] as const) {
    test(`has no serious or critical accessibility violation in ${theme}, in Simple, Expert and with each dialog open`, async ({ page }) => {
      await open(page, 'scenario=ready&lang=en&mode=expert', theme);
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);

      await page.getByRole('button', { name: 'Generate new …' }).click();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.keyboard.press('Escape');

      await page.getByRole('button', { name: 'Add …' }).click();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.keyboard.press('Escape');

      await page.getByRole('button', { name: 'Add hook …' }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Save hook' }).click();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.keyboard.press('Escape');

      await page.getByRole('tab', { name: 'Simple' }).click();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
    });
  }

  test('keeps the keyboard order: the tabs, the sections, then the page', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('tab', { name: 'Simple' }).focus();
    await page.keyboard.press('Tab');
    await expect(page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'General' })).toBeFocused();
    // Nine section entries, then the first control of the first section.
    for (let step = 0; step < 9; step += 1) await page.keyboard.press('Tab');
    await expect(row(page, 'general-language').getByRole('combobox')).toBeFocused();
  });
});

test.describe('screenshots for the visual protocol', () => {
  const RUN = 'settings';

  for (const theme of ['dark', 'light'] as const) {
    for (const lang of ['en', 'de'] as const) {
      test(`settings ${theme} ${lang}: simple, expert and the whole expert page`, async ({ page }) => {
        await open(page, `scenario=ready&lang=${lang}&mode=simple`, theme);
        await settled(page);
        await page.screenshot({ path: shotPath(RUN, 'settings', `ready-${theme}-${lang}`) });

        await open(page, `scenario=ready&lang=${lang}&mode=expert`, theme);
        await addHookAnswers(page);
        await expect(page.getByRole('table', { name: /Hooks|Hooks vor dem Start/ }).getByText(/HTTP 200/)).toBeVisible();
        await settled(page);
        await page.screenshot({ path: shotPath(RUN, 'settings', `expert-${theme}-${lang}`) });

        await page.setViewportSize({ width: 1440, height: 3905 });
        await settled(page);
        await page.screenshot({ path: shotPath(RUN, 'settings', `expertfull-${theme}-${lang}`) });
      });
    }
  }

  test('settings in the other states: a window of 800 x 520, the pseudo-locale, a lent GPU, a sleeping model, no daemon', async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 520 });
    await open(page, 'scenario=ready&lang=en&mode=simple');
    await page.screenshot({ path: shotPath(RUN, 'settings', 'ready-dark-en-small') });
    await open(page, 'scenario=ready&lang=de&mode=expert');
    await page.screenshot({ path: shotPath(RUN, 'settings', 'expert-dark-de-small') });
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(page, 'scenario=ready&lang=xx&mode=expert');
    await page.screenshot({ path: shotPath(RUN, 'settings', 'expert-dark-xx') });
    await page.setViewportSize({ width: 1440, height: 2200 });
    await open(page, 'scenario=lease&lang=en&mode=simple');
    await page.screenshot({ path: shotPath(RUN, 'settings', 'lease-dark-en') });
    await open(page, 'scenario=sleeping&lang=en&mode=simple');
    await page.screenshot({ path: shotPath(RUN, 'settings', 'sleeping-dark-en') });
    await open(page, 'scenario=daemon-gone&lang=en&mode=simple');
    await page.screenshot({ path: shotPath(RUN, 'settings', 'daemon-gone-dark-en') });
  });

  test('settings with no catalog yet: the note sits under the head, in English, German, the pseudo-locale and a small window', async ({ page }) => {
    for (const theme of ['dark', 'light'] as const) {
      for (const lang of ['en', 'de', 'xx'] as const) {
        await open(page, `scenario=empty&lang=${lang}&mode=simple`, theme);
        await settled(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        await page.screenshot({ path: shotPath(RUN, 'settings', `empty-${theme}-${lang}`) });
      }
    }
    await page.setViewportSize({ width: 800, height: 520 });
    for (const lang of ['en', 'de', 'xx'] as const) {
      await open(page, `scenario=empty&lang=${lang}&mode=expert`);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath(RUN, 'settings', `empty-dark-${lang}-small`) });
    }
  });

  test('settings at 200 % zoom (a window of 720 x 450 at twice the density)', async ({ browser, baseURL }) => {
    const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2, colorScheme: 'dark', baseURL });
    const page = await context.newPage();
    await open(page, 'scenario=ready&lang=en&mode=simple');
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath(RUN, 'settings', 'ready-dark-en-zoom200') });
    await context.close();
  });

  test('settings with each dialog open', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');
    await page.getByRole('button', { name: 'Generate new …' }).click();
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'settings', 'regenerate-dark-en') });
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Add …' }).click();
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'settings', 'credential-dark-en') });
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Add hook …' }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Save hook' }).click();
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'settings', 'hook-dark-en') });
    await push(page, { kind: 'connection', state: 'connected' });
  });
});
