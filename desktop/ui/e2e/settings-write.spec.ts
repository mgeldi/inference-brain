import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, push, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// T-09H: the Settings rows that write what they show. Restart now after a new key; the sleep policy
// (switch, minutes, saved conversations, disk space) written to the daemon one field at a time; load
// the last model; the electricity price (the daemon's tariff, also read by Activity and the Energy page); the credentials the keyring says it
// holds; and the badge on default_port. Screenshots go to target/desktop-shots/settings/.

const CANARY = 'ib_test_canary_credential_value_0001';
const TOKEN = /ib_test_[0-9a-f]{32}/;
const GIB = 1024 ** 3;
const RUN = 'settings';

type Theme = 'dark' | 'light';

interface Fixture {
  failNext(message: string): void;
  dashboard(): Promise<{ status: { hibernation: { policy: Record<string, unknown> | null } } } & Record<string, unknown>>;
  productSnapshot(): Promise<{ catalog: { settings: Record<string, unknown>; models: Record<string, unknown>[] } } & Record<string, unknown>>;
  push(event: unknown): void;
  dispatch(action: unknown): Promise<string>;
}

/** Opens Settings in the fixture: `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/settings`);
  await ready(page);
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
  await record(page);
}

/** Sends everything the page dispatches to `window.sent`, so that a test reads the action as it went out. */
async function record(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    const sent: unknown[] = [];
    Reflect.set(window, 'sent', sent);
    const original = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return original(action);
    };
  });
}

/** Every action the page dispatched since `record`, in order. */
function sent(page: Page): Promise<Record<string, unknown>[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'sent') as Record<string, unknown>[])]);
}

/** The `control` commands the page sent, in order. */
async function commands(page: Page, kind?: string): Promise<Record<string, unknown>[]> {
  const found = (await sent(page)).filter((action) => action.action === 'control').map((action) => action.command as Record<string, unknown>);
  return kind === undefined ? found : found.filter((command) => command.action === kind);
}

const row = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);

/** Opens the price dialog from the Energy row and tries a price that is not one: the dialog says what is wrong. */
async function badPrice(page: Page): Promise<void> {
  await row(page, 'energy-price').getByRole('button').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('textbox').fill('x');
  await dialog.getByRole('button', { name: /^(Save|Speichern)$/ }).click();
  await expect(dialog.getByRole('textbox')).toHaveAttribute('aria-invalid', 'true');
}
const section = (page: Page, id: string): Locator => page.locator(`section#${id}`);
const nav = (page: Page): Locator => page.getByRole('navigation', { name: /^(Sections|Bereiche)$/ });
const restartButton = (page: Page): Locator => row(page, 'connection-key').getByRole('button', { name: /^(Restart now|Jetzt neu starten)$/ });

/** The text of the page as a person would read it, and what the page keeps in its storage. */
function visibleAndStored(page: Page): Promise<string> {
  return page.evaluate(() => `${document.body.innerText}\n${JSON.stringify(localStorage)}\n${JSON.stringify(sessionStorage)}`);
}

/** The catalog's models say they use a credential, the way a catalog with `KEY=@credential:name` does. */
function useCredentialName(page: Page, name: string): Promise<void> {
  return page.evaluate(async (credential) => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    const snapshot = await api.productSnapshot();
    const [first, ...rest] = snapshot.catalog.models;
    if (first === undefined) throw new Error('no model');
    const fields = { ...(first.fields as Record<string, unknown>), env: [`API_KEY=@credential:${credential}`] };
    api.push({ kind: 'product', snapshot: { ...snapshot, catalog: { ...snapshot.catalog, models: [{ ...first, fields }, ...rest] } } });
  }, name);
}

/** Generates a new key through the dialog; a daemon that cannot take it up (`takeup=0`) is what makes the "Restart now" note appear. */
async function generateKey(page: Page): Promise<void> {
  await page.getByRole('button', { name: /Generate new|Neu erzeugen/ }).click();
  await page.getByRole('dialog').getByRole('button', { name: /Generate new key|Neuen Schlüssel erzeugen/ }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
}

test.describe('restart now after a new key', () => {
  test('restarts the daemon the shell owns, shows its own busy state while the page head says it is gone, and ends in a done line', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&takeup=0');
    await generateKey(page);
    const key = row(page, 'connection-key');
    const restart = key.getByRole('button', { name: 'Restart now' });

    await expect(key).toContainText('A new key is stored.');
    await expect(key).toContainText('until it restarts');
    await expect(key).toContainText('A restart stops the model that is running.');
    await expect(restart).toBeEnabled();
    expect(await commands(page, 'restart_daemon')).toEqual([]);

    await restart.click();
    // Its own answer while the service is away: the button is busy, the row says what is going on, the page head says the service is gone.
    await expect(key.getByRole('button', { name: 'Restarting …' })).toBeDisabled();
    await expect(key.getByRole('button', { name: 'Restarting …' })).toHaveAttribute('aria-busy', 'true');
    await expect(key.locator('[data-restart="busy"] [role="status"]')).toContainText('The background service does not answer while it restarts.');
    await expect(page.getByRole('region', { name: 'The background service (daemon) is not answering' })).toBeVisible();
    await expect(key).toBeVisible();

    await expect(key).toContainText('The background service has restarted.');
    await expect(key).toContainText('It checks the new key now.');
    await expect(key.getByRole('button', { name: /Restart/ })).toHaveCount(0);
    await expect(page.getByRole('region', { name: 'The background service (daemon) is not answering' })).toHaveCount(0);
    expect(await commands(page, 'restart_daemon')).toEqual([{ action: 'restart_daemon' }]);
    // The key is never in the text or the storage, before, during or after.
    expect(await visibleAndStored(page)).not.toMatch(TOKEN);
    expect(await calls(page)).not.toContain('token.reveal');
  });

  test('says the shell\'s words at the row when it cannot restart, keeps the note, and can be tried again', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&takeup=0');
    await generateKey(page);
    const key = row(page, 'connection-key');
    await refuseNext(page, 'this window was opened to attach only: it never stops or starts a daemon');

    await key.getByRole('button', { name: 'Restart now' }).click();
    await expect(key.getByText('this window was opened to attach only: it never stops or starts a daemon')).toBeVisible();
    await expect(key.getByRole('button', { name: 'Restart now' })).toBeEnabled();
    await expect(key).toContainText('A new key is stored.');
    await expect(key).not.toContainText('has restarted');

    // A failed job says it the same way (the shell refuses after it accepted).
    await refuseNext(page, 'the daemon did not stop in time', 'job');
    await key.getByRole('button', { name: 'Restart now' }).click();
    await expect(key.getByText('the daemon did not stop in time')).toBeVisible();
    await expect(key.getByText('this window was opened to attach only')).toHaveCount(0);

    await key.getByRole('button', { name: 'Restart now' }).click();
    await expect(key).toContainText('The background service has restarted.');
    await expect(key.getByText('the daemon did not stop in time')).toHaveCount(0);
  });

  test('says it in German', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de&takeup=0');
    await generateKey(page);
    const key = row(page, 'connection-key');

    await expect(key).toContainText('Ein Neustart beendet das laufende Modell.');
    await key.getByRole('button', { name: 'Jetzt neu starten' }).click();
    await expect(key.getByRole('button', { name: 'Startet neu …' })).toBeDisabled();
    await expect(key).toContainText('Der Hintergrunddienst wurde neu gestartet.');
  });
});

test.describe('sleep and memory', () => {
  test('shows the policy the daemon reports and writes the idle switch with that field alone', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en');
    const idle = row(page, 'sleep-idle');
    const toggle = idle.getByRole('switch', { name: 'Sleep when idle' });

    await expect(toggle).toBeChecked();
    await expect(idle.getByRole('combobox', { name: 'Idle time before sleeping' })).toContainText('after 10 min');
    await expect(idle.getByText('Not available yet:')).toHaveCount(0);

    await toggle.click();
    await expect(toggle).not.toBeChecked();
    expect(await commands(page, 'set_hibernation')).toEqual([{ action: 'set_hibernation', enabled: false }]);
    // The daemon took it up: the dashboard the page reads says so, and the other fields are as they were.
    const policy = await page.evaluate(async () => ((await (Reflect.get(window, 'ibFixture') as Fixture).dashboard()).status.hibernation.policy));
    expect(policy).toMatchObject({ enabled: false, idle_minutes: 10, max_contexts: 4, max_cache_bytes: 64 * 1024 ** 3 });
    await expect(toggle).not.toBeChecked();
  });

  test('writes the idle minutes, offering the usual times and the one in force', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en');
    const idle = row(page, 'sleep-idle');
    const minutes = idle.getByRole('combobox', { name: 'Idle time before sleeping' });

    await minutes.click();
    await expect(page.getByRole('option')).toHaveText(['after 5 min', 'after 10 min', 'after 15 min', 'after 30 min', 'after 1 h', 'after 2 h']);
    await page.getByRole('option', { name: 'after 30 min' }).click();
    await expect(minutes).toContainText('after 30 min');
    expect(await commands(page, 'set_hibernation')).toEqual([{ action: 'set_hibernation', idle_minutes: 30 }]);

    // A value the daemon runs under that is no preset is offered too, and shown.
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as Fixture;
      const dashboard = await api.dashboard();
      const status = dashboard.status as { hibernation: { policy: Record<string, unknown> } };
      api.push({ kind: 'dashboard', dashboard: { ...dashboard, status: { ...status, hibernation: { ...status.hibernation, policy: { ...status.hibernation.policy, idle_minutes: 45 } } } } });
    });
    await expect(minutes).toContainText('after 45 min');
    await minutes.click();
    await expect(page.getByRole('option')).toHaveText(['after 5 min', 'after 10 min', 'after 15 min', 'after 30 min', 'after 45 min', 'after 1 h', 'after 2 h']);
  });

  test('writes the number of saved conversations with the stepper, and a run of presses is one write', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en');
    const saved = row(page, 'sleep-saved');
    const count = saved.getByRole('spinbutton', { name: 'Most saved conversations' });
    const writes = async (): Promise<Record<string, unknown>[]> => commands(page, 'set_hibernation');

    await expect(count).toHaveAttribute('aria-valuenow', '4');
    await saved.getByRole('button', { name: 'More' }).click();
    await expect(count).toHaveAttribute('aria-valuenow', '5');
    await expect.poll(async () => (await writes()).length).toBe(1);
    await saved.getByRole('button', { name: 'Fewer' }).click();
    await expect(count).toHaveAttribute('aria-valuenow', '4');
    await expect.poll(async () => (await writes()).length).toBe(2);
    expect(await writes()).toEqual([
      { action: 'set_hibernation', max_contexts: 5 },
      { action: 'set_hibernation', max_contexts: 4 },
    ]);

    // Three quick presses down to the least are one write; one conversation is the least, and the end button goes off there.
    for (const next of ['3', '2', '1']) {
      await saved.getByRole('button', { name: 'Fewer' }).click();
      await expect(count).toHaveAttribute('aria-valuenow', next);
    }
    await expect(saved.getByRole('button', { name: 'Fewer' })).toBeDisabled();
    await expect.poll(async () => (await writes()).length).toBe(3);
    expect((await writes()).at(-1)).toEqual({ action: 'set_hibernation', max_contexts: 1 });
    await expect(count).toHaveAttribute('aria-valuenow', '1');
    const policy = await page.evaluate(async () => (await (Reflect.get(window, 'ibFixture') as Fixture).dashboard()).status.hibernation.policy);
    expect(policy).toMatchObject({ max_contexts: 1, enabled: true, idle_minutes: 10 });
  });

  test('writes the disk limit in bytes, and the rail beside it follows', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en');
    const saved = row(page, 'sleep-saved');
    const disk = saved.getByRole('combobox', { name: 'Disk space' });

    await expect(disk).toHaveText(/64 GB/);
    await expect(saved.getByRole('img', { name: /Saved conversations: .* of 64\.0 GB/ })).toBeVisible();
    await disk.click();
    await expect(page.getByRole('option')).toHaveText(['8 GB', '16 GB', '32 GB', '64 GB', '128 GB', '256 GB', '512 GB']);
    await page.getByRole('option', { name: '32 GB' }).click();

    await expect(disk).toHaveText(/32 GB/);
    expect(await commands(page, 'set_hibernation')).toEqual([{ action: 'set_hibernation', max_cache_bytes: 32 * GIB }]);
    await expect(saved.getByRole('img', { name: /Saved conversations: .* of 32\.0 GB/ })).toBeVisible();
  });

  test('puts the daemon\'s refusal at its row and takes the control back to what the daemon runs', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en');
    const saved = row(page, 'sleep-saved');
    const count = saved.getByRole('spinbutton', { name: 'Most saved conversations' });
    await refuseNext(page, 'Saved conversations must be at least one', 'job');

    await saved.getByRole('button', { name: 'More' }).click();
    await expect(saved.getByText('Saved conversations must be at least one')).toBeVisible();
    await expect(count).toHaveAttribute('aria-valuenow', '4');
    // The idle row has its own answer.
    await expect(row(page, 'sleep-idle').getByText('Saved conversations must be at least one')).toHaveCount(0);

    await refuseNext(page, 'this supervisor is externally owned', 'rejection');
    await row(page, 'sleep-idle').getByRole('switch', { name: 'Sleep when idle' }).click();
    await expect(row(page, 'sleep-idle').getByText('this supervisor is externally owned')).toBeVisible();
    await expect(row(page, 'sleep-idle').getByRole('switch', { name: 'Sleep when idle' })).toBeChecked();
  });

  test('is unknown, with no control, only while there is no daemon to report a policy', async ({ page }) => {
    await open(page, 'scenario=daemon-gone&lang=en');

    for (const id of ['sleep-idle', 'sleep-saved']) {
      await expect(row(page, id)).toContainText('Unknown while the background service is not answering.');
      await expect(row(page, id).getByRole('switch')).toHaveCount(0);
      await expect(row(page, id).getByRole('combobox')).toHaveCount(0);
      await expect(row(page, id).getByRole('spinbutton')).toHaveCount(0);
    }
    // The memory switch and the folder are the catalog's, and stay.
    await expect(page.getByRole('switch', { name: 'Save memory when switching' })).toBeEnabled();
  });
});

test.describe('load the last model at once', () => {
  test('is a real switch, off by default, written as the catalog key and marked as read at the daemon\'s start', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const last = row(page, 'general-load-last');
    const toggle = last.getByRole('switch', { name: 'Load the last model at once' });

    await expect(toggle).toBeEnabled();
    await expect(toggle).not.toBeChecked();
    await expect(last.getByText('Not available yet:')).toHaveCount(0);
    // AA1: the rule stands as text in the row; the badge marks a change that awaits a restart, and
    // on load — before the person changed anything — nothing awaits.
    await expect(last.locator('[data-when-applies]')).toHaveText('It applies after the background service restarts.');
    await expect(last.getByText('Restart needed')).toHaveCount(0);

    await toggle.click();
    await expect(toggle).toBeChecked();
    await expect(last).toContainText('Saved. It applies after the background service restarts.');
    await expect(last.getByText('Restart needed')).toBeVisible();
    expect((await sent(page)).filter((action) => action.action === 'save_settings')).toEqual([{ action: 'save_settings', settings: { load_last_model: true } }]);
    const saved = await page.evaluate(async () => (await (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot()).catalog.settings.load_last_model);
    expect(saved).toBe(true);

    await toggle.click();
    await expect(toggle).not.toBeChecked();
    expect((await sent(page)).filter((action) => action.action === 'save_settings').at(-1)).toEqual({ action: 'save_settings', settings: { load_last_model: false } });
  });

  test('puts a refusal at the row and keeps the key name for Expert', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');
    const last = row(page, 'general-load-last');
    await expect(last).toContainText('load_last_model');

    await page.evaluate(() => {
      (Reflect.get(window, 'ibFixture') as Fixture).failNext('The catalog is read-only.');
    });
    await last.getByRole('switch').click();
    await expect(last.getByText('The catalog is read-only.')).toBeVisible();
    await expect(last.getByRole('switch')).not.toBeChecked();
  });
});

test.describe('default_port', () => {
  test('says it applies at the next start of a model, not after a restart', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert');
    const port = row(page, 'gateway-port');

    // No badge on load: the rule is the row's text. The change brings the badge.
    await expect(port.locator('[data-when-applies]')).toHaveText('It applies the next time a model starts.');
    await expect(port.getByText('At next model start')).toHaveCount(0);
    await expect(port.getByText('Restart needed')).toHaveCount(0);
    // The three limits name the restart in their text, and carry no badge before a change.
    await expect(row(page, 'gateway-dwell').locator('[data-when-applies]')).toHaveText('It applies after the background service restarts.');
    await expect(row(page, 'gateway-dwell').getByText('Restart needed')).toHaveCount(0);
    await expect(row(page, 'gateway-dwell').getByText('At next model start')).toHaveCount(0);

    await port.getByRole('textbox').fill('8090');
    await port.getByRole('textbox').press('Enter');
    await expect(port).toContainText('Saved. It applies the next time a model starts. A model that is running now is not changed.');
    await expect(port.getByText('At next model start')).toBeVisible();
    await expect(port.getByText('Restart needed')).toHaveCount(0);
    await expect(port).not.toContainText('restarts');
    expect((await sent(page)).filter((action) => action.action === 'save_settings')).toEqual([{ action: 'save_settings', settings: { default_port: 8090 } }]);
  });

  test('says it in German', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de&mode=expert');
    // AA1: no badge on load; the rule is the row's own sentence.
    await expect(row(page, 'gateway-port').getByText('Beim nächsten Modellstart')).toHaveCount(0);
    await expect(row(page, 'gateway-port').locator('[data-when-applies]')).toHaveText('Wirkt beim nächsten Start eines Modells.');
    await row(page, 'gateway-port').getByRole('textbox').fill('8090');
    await row(page, 'gateway-port').getByRole('textbox').press('Enter');
    await expect(row(page, 'gateway-port')).toContainText('Gespeichert. Wirkt beim nächsten Start eines Modells.');
    // The change now awaits the next model start: the badge stands.
    await expect(row(page, 'gateway-port').getByText('Beim nächsten Modellstart')).toBeVisible();
  });

  test('refuses a port another program holds when it is entered, in plain words, and saves nothing', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert&taken=8083');
    const port = row(page, 'gateway-port');
    await port.getByRole('textbox').fill('8083');
    await port.getByRole('textbox').press('Enter');
    await expect(port).toContainText('Port 8083 is already used by another program on this PC. Choose another port, or close the program that uses it.');
    await expect(port.getByRole('textbox')).toHaveAttribute('aria-invalid', 'true');
    expect((await sent(page)).filter((action) => action.action === 'save_settings')).toEqual([]);
    expect(await calls(page)).toContain('portTaken');

    // A free port is saved as before.
    await port.getByRole('textbox').fill('8084');
    await port.getByRole('textbox').press('Enter');
    await expect(port).toContainText('Saved. It applies the next time a model starts.');
    expect((await sent(page)).filter((action) => action.action === 'save_settings')).toEqual([{ action: 'save_settings', settings: { default_port: 8084 } }]);
  });

  test('says a taken port in German', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de&mode=expert&taken=8083');
    const port = row(page, 'gateway-port');
    await port.getByRole('textbox').fill('8083');
    await port.getByRole('textbox').press('Enter');
    await expect(port).toContainText('Port 8083 ist schon von einem anderen Programm auf diesem PC belegt.');
  });
});

test.describe('electricity price', () => {
  const activityEnergy = (page: Page): Locator => page.locator('section[aria-labelledby="activity-energy"]');

  test('shows the price the daemon keeps and since when, and a button opens the dialog that Activity and the Energy page open', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const energy = row(page, 'energy-price');

    await expect(energy).toContainText('€0.32 per kWh');
    await expect(energy).toContainText(/^Electricity price[\s\S]*Since /);
    await expect(energy).toContainText('The background service keeps it, so the terminal dashboard shows the same costs.');
    await expect(energy.getByRole('textbox')).toHaveCount(0);
    await expect(energy.getByRole('combobox')).toHaveCount(0);
    await energy.getByRole('button', { name: 'Change price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await expect(dialog.getByRole('textbox', { name: 'Price' })).toHaveValue('0.32');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(energy.getByRole('button', { name: 'Change price' })).toBeFocused();
    expect(await calls(page)).not.toContain('prefs.set');
  });

  test('a daemon older than the price says so and offers no button; a window with no answer yet shows a dash', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&energy=off');
    const energy = row(page, 'energy-price');

    await expect(energy.locator('[data-unavailable]')).toHaveText('This background service does not keep an electricity price yet.');
    await expect(energy.getByRole('button')).toHaveCount(0);

    await open(page, 'scenario=daemon-gone&lang=en');
    await expect(row(page, 'energy-price').getByRole('button')).toHaveCount(0);
    await expect(row(page, 'energy-price')).not.toContainText('does not keep');
  });

  test('a price set here is a set_tariff of the daemon, from now on, and Activity reads the same one', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'energy-price').getByRole('button', { name: 'Change price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,5');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);

    expect(await commands(page, 'set_tariff')).toEqual([{ action: 'set_tariff', per_kwh: 0.5, currency: 'EUR', applies: 'from_now' }]);
    expect(await calls(page)).not.toContain('prefs.set');
    await expect(row(page, 'energy-price')).toContainText('€0.50 per kWh');
    await nav(page).getByRole('link', { name: 'Activity' }).click();
    await expect(activityEnergy(page).locator('[data-price]')).toContainText('€0.50 per kWh');
  });

  test('a new currency applies to the whole history: "From now on" is disabled, the note says why and the action says whole_history', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'energy-price').getByRole('button', { name: 'Change price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });

    await expect(dialog.getByRole('radio', { name: 'From now on' })).toBeChecked();
    await dialog.getByRole('combobox', { name: 'Currency' }).click();
    await page.getByRole('option', { name: 'USD' }).click();
    await expect(dialog.getByRole('radio', { name: 'From now on' })).toBeDisabled();
    await expect(dialog.getByRole('radio', { name: 'For the whole history' })).toBeChecked();
    await expect(dialog.getByText('A new currency applies to the whole history.')).toBeVisible();
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);

    expect(await commands(page, 'set_tariff')).toEqual([{ action: 'set_tariff', per_kwh: 0.32, currency: 'USD', applies: 'whole_history' }]);
    await nav(page).getByRole('link', { name: 'Activity' }).click();
    await expect(activityEnergy(page).locator('[data-price]')).toContainText('$0.32 per kWh');
  });

  test('refuses what is not a price in the dialog and sends nothing', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'energy-price').getByRole('button', { name: 'Change price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    const price = dialog.getByRole('textbox', { name: 'Price' });

    for (const bad of ['abc', '11', '-1', '1,000.50', '']) {
      await price.fill(bad);
      await dialog.getByRole('button', { name: 'Save' }).click();
      await expect(price).toHaveAttribute('aria-invalid', 'true');
      await expect(dialog.getByText('Enter a price such as 0.32 or 0,32.')).toBeVisible();
    }
    expect(await commands(page, 'set_tariff')).toEqual([]);
  });

  test('a refusal of the daemon is said in the dialog without its words, and the dialog stays', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'energy-price').getByRole('button', { name: 'Change price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await refuseNext(page, 'the history file at /home/someone/.local/share cannot be written', 'job');
    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,41');
    await dialog.getByRole('button', { name: 'Save' }).click();

    await expect(dialog.getByText('The price could not be saved. Details are in the logs.')).toBeVisible();
    await expect(dialog).not.toContainText('/home/');
    await expect(dialog).toBeVisible();
  });

  test('removing the price asks twice, says that earlier prices go too, and Activity then offers to set one', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'energy-price').getByRole('button', { name: 'Change price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });

    await dialog.getByRole('button', { name: 'Remove price' }).click();
    await expect(dialog.getByText('Earlier prices are removed too. No costs are shown until a new price is set.')).toBeVisible();
    expect(await commands(page, 'clear_tariff')).toEqual([]);
    await dialog.getByRole('button', { name: 'Remove all prices' }).click();
    await expect(dialog).toHaveCount(0);

    expect(await commands(page, 'clear_tariff')).toEqual([{ action: 'clear_tariff' }]);
    await expect(row(page, 'energy-price').getByRole('button', { name: 'Set price' })).toBeVisible();
    await nav(page).getByRole('link', { name: 'Activity' }).click();
    await expect(activityEnergy(page).getByRole('button', { name: 'Set price' })).toBeVisible();
    await expect(activityEnergy(page).locator('[data-cost]')).toHaveCount(0);
  });

  test('the first price applies to the whole history, says so, and accepts a comma in German', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de&price=none');
    await row(page, 'energy-price').getByRole('button', { name: 'Preis eintragen' }).click();
    const dialog = page.getByRole('dialog', { name: 'Strompreis' });

    await expect(dialog.getByText('Der erste Preis gilt auch für alles, was bisher gemessen wurde.')).toBeVisible();
    await expect(dialog.getByRole('radio')).toHaveCount(0);
    await expect(dialog.getByRole('button', { name: 'Preis entfernen' })).toHaveCount(0);
    await dialog.getByRole('textbox', { name: 'Preis' }).fill('0,45');
    await dialog.getByRole('button', { name: 'Speichern' }).click();
    await expect(dialog).toHaveCount(0);

    expect(await commands(page, 'set_tariff')).toEqual([{ action: 'set_tariff', per_kwh: 0.45, currency: 'EUR', applies: 'whole_history' }]);
    await nav(page).getByRole('link', { name: 'Aktivität' }).click();
    await expect(activityEnergy(page).locator('[data-price]')).toContainText('0,45');
  });
});

test.describe('credentials', () => {
  test('says what the keyring holds, by name: stored, not stored, and never a value', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await useCredentialName(page, 'voice-key');
    const hf = row(page, 'credential-huggingface-token');
    const voice = row(page, 'credential-voice-key');

    await expect(hf.locator('[data-state]')).toHaveText('Stored');
    await expect(voice.locator('[data-state]')).toHaveText('Not stored');
    await expect(voice).toContainText('Used by 1 model');
    await expect(hf.getByRole('button', { name: 'Remove …' })).toBeEnabled();
    // Nothing to remove where nothing is stored.
    await expect(voice.getByRole('button', { name: 'Remove …' })).toBeDisabled();
    await expect(section(page, 'credentials')).not.toContainText('The system keyring is locked');
    expect(await visibleAndStored(page)).not.toContain(CANARY);
  });

  test('moves to stored when a value is saved and back when it is removed, from the keyring\'s own answer', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await useCredentialName(page, 'voice-key');
    const voice = row(page, 'credential-voice-key');
    const read = async (): Promise<number> => (await calls(page)).filter((call) => call === 'credentials').length;
    await expect(voice.locator('[data-state]')).toHaveText('Not stored');
    const before = await read();

    await voice.getByRole('button', { name: 'Set value …' }).click();
    const dialog = page.getByRole('dialog', { name: 'Set voice-key' });
    await dialog.getByLabel('Value').fill(CANARY);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);
    await expect(voice.locator('[data-state]')).toHaveText('Stored');
    await expect(voice).toContainText('Saved in the system keyring.');
    expect(await read()).toBeGreaterThan(before);
    expect(await visibleAndStored(page)).not.toContain(CANARY);
    expect(await page.content()).not.toContain(CANARY);

    await voice.getByRole('button', { name: 'Remove …' }).click();
    await page.getByRole('dialog', { name: 'Remove voice-key?' }).getByRole('button', { name: 'Remove' }).click();
    await expect(voice.locator('[data-state]')).toHaveText('Not stored');
    await expect(voice.getByRole('button', { name: 'Remove …' })).toBeDisabled();
  });

  test('keeps a name added in this session listed, and says it is stored', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Add …' }).click();
    const dialog = page.getByRole('dialog', { name: 'Add a credential' });
    await dialog.getByLabel('Name').fill('acme-registry');
    await dialog.getByLabel('Value').fill(CANARY);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);

    const added = row(page, 'credential-acme-registry');
    await expect(added).toContainText('Added in this session');
    await expect(added.locator('[data-state]')).toHaveText('Stored');
  });

  test('says nothing is known when the keyring is locked: every name is unknown and none is "not stored"', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&keyring=locked');
    await useCredentialName(page, 'voice-key');
    const credentials = section(page, 'credentials');

    await expect(credentials).toContainText('The system keyring is locked or cannot be reached.');
    await expect(credentials).toContainText('Nothing is known about which credentials are stored.');
    await expect(credentials.locator('[data-state]')).toHaveText(['Unknown', 'Unknown']);
    await expect(credentials).not.toContainText('Not stored');
    await expect(credentials).not.toContainText('Stored');

    // A write the keyring refuses is answered in the dialog, and the value is not kept.
    await row(page, 'credential-huggingface-token').getByRole('button', { name: 'Set value …' }).click();
    const dialog = page.getByRole('dialog', { name: 'Set huggingface-token' });
    await dialog.getByLabel('Value').fill(CANARY);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog.getByText('The system keyring is locked.')).toBeVisible();
    await expect(dialog.getByLabel('Value')).toHaveValue('');
    expect(await visibleAndStored(page)).not.toContain(CANARY);
  });

  test('reads again when the connection to the daemon changes', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const read = async (): Promise<number> => (await calls(page)).filter((call) => call === 'credentials').length;
    await expect.poll(read).toBeGreaterThan(0);
    const before = await read();

    await push(page, { kind: 'connection', state: 'lost' });
    await push(page, { kind: 'connection', state: 'connected' });
    await expect.poll(read).toBeGreaterThan(before);
  });

  test('says in German what the keyring holds', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de');
    await expect(row(page, 'credential-huggingface-token').locator('[data-state]')).toHaveText('Gespeichert');
    await page.goto('/?scenario=ready&lang=de&theme=dark&keyring=locked#/settings');
    await ready(page);
    await expect(section(page, 'credentials')).toContainText('Der Schlüsselbund des Systems ist gesperrt oder nicht erreichbar.');
    await expect(row(page, 'credential-huggingface-token').locator('[data-state]')).toHaveText('Unbekannt');
  });
});

test.describe('structure of the changed sections', () => {
  for (const [lang, viewport] of [
    ['en', { width: 1440, height: 900 }],
    ['de', { width: 1440, height: 900 }],
    ['en', { width: 800, height: 520 }],
    ['de', { width: 800, height: 520 }],
  ] as const) {
    test(`has no horizontal overflow, console problem or foreign request in ${lang} at ${String(viewport.width)} x ${String(viewport.height)}`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await page.setViewportSize(viewport);
      await open(page, `scenario=sleeping&lang=${lang}&mode=expert&keyring=locked&takeup=0`);
      await generateKey(page);
      await useCredentialName(page, 'a-rather-long-credential-name-for-a-model-that-needs-one');
      await settled(page);

      expect(await overflow(page)).toBeLessThanOrEqual(0);
      const wide = await page.evaluate(() => {
        const main = document.getElementById('main');
        return main === null ? 0 : main.scrollWidth - main.clientWidth;
      });
      expect(wide).toBeLessThanOrEqual(0);
      // A refusal at the sleep rows and a bad price take room too.
      await refuseNext(page, 'Saved conversations must be at least one', 'job');
      await row(page, 'sleep-saved').getByRole('button', { name: /More|Mehr/ }).click();
      await badPrice(page);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }

  for (const theme of ['dark', 'light'] as const) {
    test(`has no serious or critical accessibility violation in ${theme} with the new rows, notes and states`, async ({ page }) => {
      await open(page, 'scenario=sleeping&lang=en&mode=expert&takeup=0', theme);
      await generateKey(page);
      await useCredentialName(page, 'voice-key');
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);

      // Busy and failed restart.
      await refuseNext(page, 'this window was opened to attach only');
      await row(page, 'connection-key').getByRole('button', { name: 'Restart now' }).click();
      await expect(row(page, 'connection-key').getByText('this window was opened to attach only')).toBeVisible();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await row(page, 'connection-key').getByRole('button', { name: 'Restart now' }).click();
      await expect(row(page, 'connection-key').getByRole('button', { name: 'Restarting …' })).toBeVisible();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await expect(row(page, 'connection-key')).toContainText('has restarted');

      // The price wrong in its dialog, the port row saved with its badge and message.
      await badPrice(page);
      await page.keyboard.press('Escape');
      await row(page, 'gateway-port').getByRole('textbox').fill('8090');
      await row(page, 'gateway-port').getByRole('textbox').press('Enter');
      await expect(row(page, 'gateway-port')).toContainText('Saved. It applies the next time a model starts.');
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);

      // A locked keyring.
      await page.goto(`/?scenario=sleeping&lang=en&mode=expert&keyring=locked&theme=${theme}#/settings`);
      await ready(page);
      await expect(section(page, 'credentials')).toContainText('locked');
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
    });
  }
});

test.describe('screenshots for the visual protocol', () => {
  /** The shot of a section, with the page head and the navigation left out. */
  async function shotOf(page: Page, id: string, name: string): Promise<void> {
    await settled(page);
    await section(page, id).screenshot({ path: shotPath(RUN, 'settings', name) });
  }

  for (const theme of ['dark', 'light'] as const) {
    for (const lang of ['en', 'de'] as const) {
      test(`the changed rows in ${theme} ${lang}`, async ({ page }) => {
        await open(page, `scenario=sleeping&lang=${lang}&mode=expert&takeup=0`, theme);
        await useCredentialName(page, 'voice-key');
        await shotOf(page, 'cache', `write-sleep-${theme}-${lang}`);
        await shotOf(page, 'energy', `write-energy-${theme}-${lang}`);
        await shotOf(page, 'credentials', `write-credentials-${theme}-${lang}`);
        await shotOf(page, 'general', `write-general-${theme}-${lang}`);
        await shotOf(page, 'gateway', `write-gateway-${theme}-${lang}`);

        // After saving the port and the last-model switch: the badges and the saved messages.
        await row(page, 'general-load-last').getByRole('switch').click();
        await row(page, 'gateway-port').getByRole('textbox').fill('8090');
        await row(page, 'gateway-port').getByRole('textbox').press('Enter');
        await expect(row(page, 'gateway-port').locator('[id$="-message"]')).toBeVisible();
        await shotOf(page, 'general', `write-general-saved-${theme}-${lang}`);
        await shotOf(page, 'gateway', `write-gateway-saved-${theme}-${lang}`);

        // The restart note: ready, busy, failed, done.
        await row(page, 'connection-key').scrollIntoViewIfNeeded();
        await generateKey(page);
        await shotOf(page, 'connection', `write-restart-ready-${theme}-${lang}`);
        await refuseNext(page, lang === 'en' ? 'this window was opened to attach only: it never stops or starts a daemon' : 'dieses Fenster wurde nur zum Anhängen geöffnet', 'rejection');
        await restartButton(page).click();
        await expect(row(page, 'connection-key').locator('svg.lucide-circle-alert')).toBeVisible();
        await shotOf(page, 'connection', `write-restart-failed-${theme}-${lang}`);
        await restartButton(page).click();
        await expect(row(page, 'connection-key').getByRole('button', { name: /Restarting|Startet neu/ })).toBeVisible();
        await shotOf(page, 'connection', `write-restart-busy-${theme}-${lang}`);
        await expect(row(page, 'connection-key').getByRole('button', { name: /Restart|neu starten/ })).toHaveCount(0);
        await shotOf(page, 'connection', `write-restart-done-${theme}-${lang}`);
      });
    }
  }

  test('the changed rows with a locked keyring, a refusal, a wrong price and in a small window', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en&mode=expert&keyring=locked');
    await useCredentialName(page, 'voice-key');
    await shotOf(page, 'credentials', 'write-credentials-locked-dark-en');

    await refuseNext(page, 'Saved conversations must be at least one', 'job');
    await row(page, 'sleep-saved').getByRole('button', { name: 'More' }).click();
    await expect(row(page, 'sleep-saved').getByText('Saved conversations must be at least one')).toBeVisible();
    await shotOf(page, 'cache', 'write-sleep-refused-dark-en');
    await badPrice(page);
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'settings', 'write-energy-invalid-dark-en') });
    await page.keyboard.press('Escape');

    await page.setViewportSize({ width: 800, height: 520 });
    await settled(page);
    await shotOf(page, 'cache', 'write-sleep-dark-en-small');
    await shotOf(page, 'credentials', 'write-credentials-locked-dark-en-small');
    await shotOf(page, 'energy', 'write-energy-dark-en-small');
    await shotOf(page, 'connection', 'write-connection-dark-en-small');
    await page.screenshot({ path: shotPath(RUN, 'settings', 'write-page-dark-en-small') });
  });

  test('the whole page in German with the new rows', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 3300 });
    await open(page, 'scenario=sleeping&lang=de&mode=expert');
    await useCredentialName(page, 'voice-key');
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'settings', 'write-page-dark-de') });
    await page.screenshot({ path: shotPath(RUN, 'settings', 'write-page-dark-de-clip'), clip: { x: 0, y: 0, width: 1440, height: 900 } });
  });
});
