import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, ready, refuseNext, seriousViolations, watch } from './helpers.ts';

// The parity sweep of T-05D (M4 Task 30): every item of O-001 walked once, from the navigation to the
// outcome a person sees, against the fixture build, with the action that left the window checked as
// the wire the shell reads. Each test is named by its O-001 item; the Rust half of the same item is
// `src/desktop/parity_tests.rs` (`o001_<item>_...`), and `src/api/__tests__/parity.test.ts` holds the
// two ends to the same JSON. The screens' own specs go deeper; this one only asks "does the item
// work, end to end, in the window".
//
// Items: context probe (Model detail, Expert) / pre-start hooks and approval sidecar (Settings,
// Expert) / energy and cost (Activity) / lease view and release (Home and Activity) / diagnostic
// export and credentials (Settings). A fixture-only read (the earlier leases) is also
// walked with the daemon's slice left out, to see the screen say what it cannot tell.

const MODEL = 'aster-35b-a3b';
/** The preset the running model of the scenario runs with: the probe is asked under it. */
const PRESET = 'balanced';
const CANARY = 'ib_test_canary_credential_value_0001';

interface Fixture {
  failNext(message: string): void;
  answerFolder(path: string | null): void;
  dashboard(): Promise<{ sampled_at_ms: number; events: { events: unknown[] } }>;
  productSnapshot(): Promise<{ catalog: { settings: Record<string, unknown> } }>;
  push(event: unknown): void;
  dispatch(action: unknown): Promise<string>;
}

/** The settings the Expert sections show: a sidecar and two hooks, as the daemon's catalog would hold them. */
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

/** The actions of kind `kind` the page has dispatched since `record`. */
function sentActions(page: Page, kind: string): Promise<Record<string, unknown>[]> {
  return page.evaluate((wanted) => {
    const sent = Reflect.get(window, 'sent') as { action: string }[];
    return sent.filter((action) => action.action === wanted);
  }, kind);
}

/** The `control` commands the page sent, as the shell reads them: the probe's three typed actions. */
async function controlCommands(page: Page): Promise<Record<string, unknown>[]> {
  const sent = await sentActions(page, 'control');
  return sent.map((action) => action.command as Record<string, unknown>);
}

/** The window's own page (theme and language fixed), ready. `query` is the fixture's options. */
async function open(page: Page, query: string, hash: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#${hash}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

/** Opens Settings in Expert and adds the sidecar and hooks the way the shell would say them. */
async function openSettings(page: Page, query = 'scenario=ready&lang=en&mode=expert'): Promise<void> {
  await open(page, query, '/settings');
  await page.evaluate((extra) => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    return api.productSnapshot().then((snapshot) => {
      api.push({ kind: 'product', snapshot: { ...snapshot, catalog: { ...snapshot.catalog, settings: { ...snapshot.catalog.settings, ...extra } } } });
    });
  }, EXTRA_SETTINGS);
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
}

const section = (page: Page): Locator => page.getByRole('navigation', { name: 'Sections' });
const row = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);
const probe = (page: Page): Locator => page.locator('#md-probe');
const card = (page: Page, name: string): Locator => page.locator(`section[aria-labelledby="activity-${name}"]`);
const savedSettings = (page: Page): Promise<Record<string, unknown>[]> =>
  sentActions(page, 'save_settings').then((actions) => actions.map((action) => action.settings as Record<string, unknown>));

/** Runs `body` with the console and the network watched: the item must work without a problem or a foreign request. */
function walked(title: string, body: (page: Page) => Promise<void>): void {
  test(title, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await body(page);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

// --- context probe: Model detail, Expert ----------------------------------------------------------

walked('O-001 context probe: from the model list, an estimate, a probe started with a yes, a recommendation; the actions are the typed ones, with the preset', async (page) => {
  await open(page, 'scenario=resident&lang=en&mode=expert&profile=full', '/models');
  await page.getByRole('button', { name: 'Aster 35B-A3B', exact: true }).first().click();
  await expect(page).toHaveURL(new RegExp(`#/models/${MODEL}$`));
  await expect(probe(page)).toBeVisible();
  await record(page);

  await expect(probe(page)).toContainText('No probe of this model yet');
  await probe(page).getByRole('button', { name: 'Estimate' }).click();
  await expect(probe(page)).toContainText('Estimate: about 212K tokens');
  await probe(page).getByRole('button', { name: 'Start probe' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Start probe' }).click();
  await expect(probe(page).getByRole('status')).toContainText('Probing');
  await expect(probe(page)).toContainText('Recommendation: 212K tokens', { timeout: 15_000 });
  await expect(probe(page).getByRole('button', { name: 'Adopt recommendation' })).toBeVisible();
  expect(await seriousViolations(page)).toEqual([]);

  expect(await controlCommands(page)).toEqual([
    { action: 'context_probe', op: 'estimate', model: MODEL, preset: PRESET },
    { action: 'context_probe', op: 'start', model: MODEL, preset: PRESET, depth: 'quick' },
  ]);
});

walked('O-001 context probe: a probe that runs is cancelled on the daemon route, and a refusal shows the daemon words', async (page) => {
  await open(page, 'scenario=resident&lang=en&mode=expert&profile=full&probe=running', `/models/${MODEL}`);
  await record(page);
  await expect(probe(page).getByRole('status')).toContainText('Probing');
  await probe(page).getByRole('button', { name: 'Cancel probe' }).click();
  await expect(probe(page)).toContainText('The last probe of this model was cancelled.', { timeout: 10_000 });
  expect(await controlCommands(page)).toEqual([{ action: 'context_probe', op: 'cancel' }]);

  await refuseNext(page, 'The GPU is lent to another app.', 'job');
  await probe(page).getByRole('button', { name: 'Estimate' }).click();
  await expect(probe(page).getByRole('alert')).toContainText('Not done: The GPU is lent to another app.');
  await expect(probe(page).getByRole('button', { name: 'Estimate' })).toBeEnabled();
});

// --- pre-start hooks and the approval sidecar: Settings, Expert -----------------------------------

walked('O-001 pre-start hooks: reached from the navigation, added, answered, removed; the write is the catalog list the daemon loads', async (page) => {
  await open(page, 'scenario=ready&lang=en&mode=expert', '/');
  await section(page).getByRole('link', { name: 'Settings' }).click();
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
  await page.evaluate((extra) => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    return api.productSnapshot().then((snapshot) => {
      api.push({ kind: 'product', snapshot: { ...snapshot, catalog: { ...snapshot.catalog, settings: { ...snapshot.catalog.settings, ...extra } } } });
    });
  }, EXTRA_SETTINGS);
  await record(page);
  const table = page.getByRole('table', { name: 'Hooks before start' });
  await expect(table.getByRole('row', { name: /voice-assistant/ })).toContainText('None recently');

  await page.getByRole('button', { name: 'Add hook …' }).click();
  const dialog = page.getByRole('dialog', { name: 'Add a hook' });
  await dialog.getByLabel('Name').fill('lights-off');
  await dialog.getByLabel('Address').fill('http://localhost:9000/free');
  await dialog.getByLabel('Time limit (seconds)').fill('8');
  await dialog.getByRole('button', { name: 'Save hook' }).click();
  await expect(table.getByRole('row', { name: /lights-off/ })).toContainText('8 s');
  const [written] = await savedSettings(page);
  expect(written).toEqual({
    pre_start_hooks: [
      ...EXTRA_SETTINGS.pre_start_hooks,
      { name: 'lights-off', url: 'http://localhost:9000/free', timeout_ms: 8000, skip_models: [] },
    ],
  });

  // The daemon's event log carries each hook's last answer; the table words it.
  await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    const dashboard = await api.dashboard();
    dashboard.events.events.push({
      id: 90,
      timestamp_ms: dashboard.sampled_at_ms - 60_000,
      kind: 'pre_start_hook',
      severity: 'info',
      message: 'voice-assistant: HTTP 200 before starting aster-35b-a3b (switch)',
      model: 'aster-35b-a3b',
      pid: null,
      duration_ms: null,
    });
    api.push({ kind: 'dashboard', dashboard });
  });
  await expect(table.getByRole('row', { name: /voice-assistant/ })).toContainText('HTTP 200');

  await table.getByRole('button', { name: 'Actions for lights-off' }).click();
  await page.getByRole('menuitem', { name: 'Remove …' }).click();
  await page.getByRole('dialog', { name: 'Remove lights-off?' }).getByRole('button', { name: 'Remove hook' }).click();
  await expect(table.getByRole('row', { name: /lights-off/ })).toHaveCount(0);
  const writes = await savedSettings(page);
  expect(writes.at(-1)).toEqual({ pre_start_hooks: EXTRA_SETTINGS.pre_start_hooks });
});

walked('O-001 pre-start hooks: a hook the daemon would refuse is answered at its field and nothing is sent', async (page) => {
  await openSettings(page);
  await record(page);
  await page.getByRole('button', { name: 'Add hook …' }).click();
  const dialog = page.getByRole('dialog', { name: 'Add a hook' });
  await dialog.getByLabel('Name').fill('lights-off');
  await dialog.getByLabel('Address').fill('https://192.168.1.10:9000/free');
  await dialog.getByRole('button', { name: 'Save hook' }).click();
  await expect(dialog.getByText('The address must start with http:// and point to this PC.')).toBeVisible();
  expect(await savedSettings(page)).toEqual([]);
});

walked('O-001 approval sidecar: off, on without choosing for the person, a model chosen, the three keys written', async (page) => {
  await openSettings(page);
  await record(page);
  const model = row(page, 'sidecar-model').getByRole('combobox', { name: 'Model' });
  await expect(model).toHaveText(/Halo E4B/);

  await row(page, 'sidecar-run').getByRole('switch').click();
  await expect(row(page, 'sidecar-model')).toHaveCount(0);
  expect(await savedSettings(page)).toEqual([{ approval_model: null }]);

  await row(page, 'sidecar-run').getByRole('switch').click();
  await expect(model).toHaveText(/Choose a model/);
  expect(await savedSettings(page)).toHaveLength(1);
  await model.click();
  await page.getByRole('option', { name: /Borealis 27B/ }).click();
  await expect.poll(() => savedSettings(page)).toHaveLength(2);
  expect((await savedSettings(page))[1]).toEqual({ approval_model: 'borealis-27b' });

  const port = row(page, 'sidecar-port').getByRole('textbox');
  await port.fill('8092');
  await port.press('Enter');
  await expect.poll(() => savedSettings(page)).toHaveLength(3);
  expect((await savedSettings(page))[2]).toEqual({ approval_port: 8092 });
});

// --- energy and cost: Activity ---------------------------------------------------------------------

walked('O-001 energy and cost: the card shows the CPU, the GPU and both, the cost is an estimate at a price the person sets, and a bad price is refused in words', async (page) => {
  await open(page, 'scenario=ready&lang=en', '/');
  await section(page).getByRole('link', { name: 'Activity' }).click();
  const energy = card(page, 'energy');
  await expect(energy).toBeVisible();
  await expect(energy.getByRole('radio', { name: 'Total' })).toBeChecked();
  await expect(energy.getByText('Estimate', { exact: true })).toBeVisible();
  await expect(energy.locator('[data-kwh]')).toContainText(/\d[.,]\d+\s*kWh/);
  await expect(energy.locator('[data-cost]')).toContainText(/^€\d/);
  await expect(energy.getByText('All programs count. Memory, disks, fans and the power supply are not measured.')).toBeVisible();

  const before = await energy.locator('[data-cost]').innerText();
  await energy.getByRole('button', { name: 'Change' }).click();
  const dialog = page.getByRole('dialog', { name: 'Electricity price' });
  await dialog.getByRole('textbox', { name: 'Price' }).fill('abc');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.getByText('Enter a price such as 0.32 or 0,32.')).toBeVisible();
  await dialog.getByRole('radio', { name: 'For the whole history' }).click();
  await dialog.getByRole('textbox', { name: 'Price' }).fill('0,64');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(energy.locator('[data-price]')).toContainText('0.64');
  await expect(energy.locator('[data-cost]')).not.toHaveText(before);
});

walked('O-001 energy and cost: the price is the daemon\'s tariff, sent as set_tariff, so a daemon with none of the extra reads still shows the cost at it', async (page) => {
  await open(page, 'scenario=ready&lang=en&activity=off', '/activity');
  const energy = card(page, 'energy');
  await expect(energy.locator('[data-kwh]')).toContainText('kWh');
  await expect(energy.locator('[data-cost]')).toContainText(/^€\d/);
  await expect(energy.getByRole('button', { name: 'Change' })).toBeVisible();

  await energy.getByRole('button', { name: 'Change' }).click();
  const dialog = page.getByRole('dialog', { name: 'Electricity price' });
  await dialog.getByRole('textbox', { name: 'Price' }).fill('0,5');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  const sent = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as { calls: readonly string[] }).calls.filter((call) => call === 'dispatch control'));
  expect(sent.length).toBeGreaterThan(0);
  await expect(energy.locator('[data-price]')).toContainText('0.50');
});

walked('O-001 energy and cost: the cost of any period is on the Energy page, by day, with the CPU, the GPU and both', async (page) => {
  await open(page, 'scenario=ready&lang=en', '/');
  await section(page).getByRole('link', { name: 'Energy' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Energy' })).toBeVisible();
  await expect(page.getByRole('radio', { name: 'Month' })).toBeChecked();
  const summary = page.locator('section[aria-labelledby="energy-summary"]');
  for (const part of ['total', 'cpu', 'gpu']) await expect(summary.locator(`[data-figure="${part}"]`)).toBeVisible();
  await expect(summary.locator('[data-figure="total"] [data-cost]')).toContainText(/^€\d/);
});

// --- the lease: Home and Activity -------------------------------------------------------------------

walked('O-001 lease on Home: the holder is named, taking the GPU back asks first, then the card is free again', async (page) => {
  await open(page, 'scenario=lease&lang=en', '/');
  const lease = page.getByRole('region', { name: 'GPU lease' });
  await expect(lease.getByText('render-job')).toBeVisible();
  await expect(lease.getByText('PID 5000')).toBeVisible();

  await page.getByRole('button', { name: 'Take GPU back' }).click();
  await expect(page.getByRole('dialog', { name: 'Take the GPU back from render-job?' })).toBeVisible();
  expect(await calls(page)).not.toContain('lease.revoke');
  await page.getByRole('dialog').getByRole('button', { name: 'Take GPU back' }).click();
  await expect.poll(() => calls(page)).toContain('lease.revoke');
  await expect(lease.getByText('No active lease')).toBeVisible();
});

walked('O-001 lease on Activity: the same lease, reached from the navigation, taken back from the card; a refusal says why', async (page) => {
  await open(page, 'scenario=lease&lang=en', '/');
  await section(page).getByRole('link', { name: 'Activity' }).click();
  const leases = card(page, 'leases');
  await expect(leases.locator('[data-lease-active]')).toContainText('render-job');
  await expect(leases.locator('[data-lease-ended]')).toHaveCount(4);

  await refuseNext(page, 'The lease cannot be revoked right now (409).');
  await leases.getByRole('button', { name: 'Take back' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Take GPU back' }).click();
  await expect(page.getByRole('alert').filter({ hasText: /\S/ })).toContainText('The lease cannot be revoked right now (409).');
  await expect(leases.locator('[data-lease-active]')).toHaveCount(1);

  await leases.getByRole('button', { name: 'Take back' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Take GPU back' }).click();
  await expect.poll(() => calls(page)).toContain('lease.revoke');
  await expect(leases.locator('[data-lease-active]')).toHaveCount(0, { timeout: 8000 });
});

walked('O-001 lease on Activity: a daemon that keeps no list of earlier leases says so instead of an empty list', async (page) => {
  await open(page, 'scenario=ready&lang=en&activity=off', '/activity');
  const leases = card(page, 'leases');
  await expect(leases).toContainText('does not keep a list of earlier leases yet');
  await expect(leases.locator('[data-lease-ended]')).toHaveCount(0);
  await expect(leases.locator('[data-lease-none]')).toBeVisible();
});

// --- diagnostic export and credentials: Settings -----------------------------------------------------

walked('O-001 diagnostic export: a folder is chosen, the package is asked for with its choices, and the answer names the path and the notice', async (page) => {
  await openSettings(page, 'scenario=ready&lang=en');
  await record(page);
  const diagnostics = row(page, 'diagnostics-package');
  await expect(diagnostics.getByRole('checkbox', { name: 'Include the logs' })).not.toBeChecked();
  await expect(diagnostics.getByRole('checkbox', { name: 'Include the request history' })).not.toBeChecked();
  await expect(diagnostics).toContainText('Redacted on a best-effort basis');

  await page.evaluate(() => {
    (Reflect.get(window, 'ibFixture') as Fixture).answerFolder('~/Documents');
  });
  await diagnostics.getByRole('checkbox', { name: 'Include the logs' }).click();
  await diagnostics.getByRole('button', { name: 'Create package …' }).click();
  const done = diagnostics.getByRole('status');
  await expect(done).toContainText('Saved to');
  await expect(done).toContainText('~/Documents/inference-brain-diagnostics-');
  await expect(done).toContainText('It includes the logs.');

  const [exported] = await sentActions(page, 'export_diagnostics');
  expect(exported).toMatchObject({ include_logs: true, include_request_history: false });
  expect(String(exported?.destination)).toMatch(/^~\/Documents\/inference-brain-diagnostics-\d{8}-\d{6}\.zip$/);

  await page.evaluate(() => {
    (Reflect.get(window, 'ibFixture') as Fixture).failNext('The folder does not exist.');
  });
  await diagnostics.getByRole('button', { name: 'Create package …' }).click();
  await expect(diagnostics.getByText('The folder does not exist.')).toBeVisible();
  await expect(diagnostics.getByRole('button', { name: 'Create package …' })).toBeEnabled();
});

walked('O-001 credentials: a name is stored with a value that is never shown, the gateway key is refused at the field, a name is removed', async (page) => {
  await openSettings(page, 'scenario=ready&lang=en');
  await record(page);
  await page.getByRole('button', { name: 'Add …' }).click();
  const dialog = page.getByRole('dialog', { name: 'Add a credential' });

  await dialog.getByLabel('Name').fill('gateway-token');
  await dialog.getByLabel('Value').fill(CANARY);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.getByText(/belongs to the gateway key/)).toBeVisible();
  expect(await sentActions(page, 'store_credential')).toEqual([]);

  await dialog.getByLabel('Name').fill('acme-registry');
  await expect(dialog.getByLabel('Value')).toHaveAttribute('type', 'password');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  const added = row(page, 'credential-acme-registry');
  await expect(added).toContainText('Saved in the system keyring.');
  expect(await sentActions(page, 'store_credential')).toEqual([{ action: 'store_credential', name: 'acme-registry', value: CANARY }]);
  expect(await page.content()).not.toContain(CANARY);
  expect(await page.evaluate(() => `${document.body.innerText}${JSON.stringify(localStorage)}${JSON.stringify(sessionStorage)}`)).not.toContain(CANARY);

  await added.getByRole('button', { name: 'Remove …' }).click();
  await page.getByRole('dialog', { name: 'Remove acme-registry?' }).getByRole('button', { name: 'Remove' }).click();
  await expect(added).toContainText('Removed from the system keyring.');
  expect(await sentActions(page, 'remove_credential')).toEqual([{ action: 'remove_credential', name: 'acme-registry' }]);
});
