import { expect, test, type Page } from '@playwright/test';

import { ready, refuseNext } from './helpers.ts';

// The Models screen of the owner's Windows PC after "Set up and start" (`windows`): the documents are
// the ones the installed daemon serves there. The fixtures served nicer data than that daemon, and the
// installed app showed grey "not rated" cards, the engines' raw ids, a file name as a model's name, no
// suggestions under "Suitable for this PC" and a "Tight" warning while its own model filled the card.

async function open(page: Page, lang = 'de'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=windows&lang=${lang}&mode=simple&theme=dark#/models`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const NBSP = ' ';

const cards = (page: Page) => page.getByRole('main').getByRole('list').getByRole('listitem');

test('every card is rated, names its engine and a readable name', async ({ page }) => {
  await open(page);
  const list = cards(page);
  await expect(list).toHaveCount(2);
  await expect(page.getByRole('main')).not.toContainText('Noch nicht bewertet');
  const swift = list.filter({ has: page.getByRole('heading', { name: 'Swift 1.5 IQ3_S' }) });
  // The card says where the launch stands, figures first, and names the file's size as the file's.
  await expect(swift).toContainText(/[\d,]+\sGB Grafikkarte · [\d,]+\sGB Arbeitsspeicher/);
  await expect(swift).toContainText(/Datei [\d,]+\sGB/);
  await expect(swift).not.toContainText('Nutzt auch Arbeitsspeicher');
  await expect(swift).toContainText('Strata');
  const qwen = list.filter({ has: page.getByRole('heading', { name: 'Qwen3.5-2B', exact: true }) });
  await expect(qwen).toContainText(/[\d,]+\sGB Grafikkarte/);
  await expect(qwen).toContainText('llama.cpp');
  await expect(page.getByRole('main')).not.toContainText('llama-cpp');
});

test('a page file too small keeps the placement, adds the short lead and puts the figures in the tooltip', async ({ page }) => {
  // The card read the whole caution, cut after two lines, in place of "Nutzt auch Arbeitsspeicher".
  // The daemon marks only the pack whose need is more than the fixed page file grants; the model that fits says nothing of it.
  for (const view of ['cards', 'list']) {
    await page.goto(`/?scenario=windows&lang=de&mode=simple&view=${view}&theme=dark#/models`);
    await ready(page);
    const main = page.getByRole('main');
    // The card says the placement's figures, which leave no room for the lead on its two lines: the
    // warning sign stays and the lead opens the tooltip. The list keeps the words and the lead.
    const cardsView = view === 'cards';
    const label = main.getByText(cardsView ? /^[\d,]+\sGB Grafikkarte · [\d,]+\sGB Arbeitsspeicher$/ : 'Nutzt auch Arbeitsspeicher · Auslagerungsdatei zu klein.', { exact: true });
    await expect(label).toBeVisible();
    await expect(label).toHaveAttribute(
      'title',
      new RegExp(`^${cardsView ? 'Auslagerungsdatei zu klein\\. ' : ''}Windows darf die Auslagerungsdatei auf diesem PC nicht vergrößern\\. Das Modell braucht etwa 77 GB .* 74 GB\\. .*automatisch verwalten`),
    );
    expect(await label.evaluate((element) => element.scrollHeight <= element.clientHeight + 1)).toBe(true);
    await expect(main.getByText('Auslagerungsdatei zu klein.')).toHaveCount(1);
    await expect(main.getByText(cardsView ? /^[\d,]+\sGB Grafikkarte$/ : 'Passt auf die Grafikkarte', { exact: true }).first()).toBeVisible();
    await expect(main).not.toContainText('Commit');
  }
});

test('the recommendation fills "Suitable for this PC" without the models that are here', async ({ page }) => {
  await open(page);
  const table = page.getByRole('table', { name: 'Empfehlungen für diesen PC' });
  await expect(table).toBeVisible();
  await expect(page.getByText('Noch keine getesteten Vorschläge verfügbar.')).toHaveCount(0);
  const names = await table.locator('[data-slot="suggestion-name"]').allTextContents();
  expect(names.length).toBeGreaterThan(0);
  expect(names).not.toContain('Swift 1.5 IQ3_S');
  expect(names).not.toContain('Qwen3.5 2B');
});

test('the sidebar does not call the card tight while its own model fills it', async ({ page }) => {
  await open(page);
  const meter = page.locator('[data-meter="resources"]');
  await expect(meter).toBeVisible();
  await expect(meter).not.toContainText('Knapp');
});

test('"Set up" of a suggestion opens the setup on that pair and starts nothing yet', async ({ page }) => {
  // The row started an 87 GB download at once, with no size, no progress and no cancel. It
  // leads into the setup's own step, which shows the size and the time first and then the progress.
  await open(page);
  const table = page.getByRole('table', { name: 'Empfehlungen für diesen PC' });
  const button = table.getByRole('button', { name: /einrichten$/ }).first();
  const label = (await button.getAttribute('aria-label'))?.replace(/ einrichten$/, '') ?? '';
  expect(label).not.toBe('');
  await button.click();
  await expect(page).toHaveURL(/#\/wizard$/);
  await expect(page.getByRole('radio', { checked: true }).filter({ hasText: label })).toHaveCount(1);
  await expect(page.getByRole('heading', { name: /wird eingerichtet/ })).toHaveCount(0);
});

test('the sidebar draws the running model in its colour on a board that names no memory of it', async ({ page }) => {
  // On Windows the driver names no memory of the model's process; the bars were grey and the
  // legend said "Belegt" ("Still nothing is blue"). The daemon attributes the share the load took.
  await open(page);
  const meter = page.locator('[data-meter="resources"]');
  await expect(meter.locator('[data-meter-legend-unattributed]')).toHaveCount(0);
  await expect(meter).toContainText('Modell');
});

test('the model page says "Grafikkarte" in the simple view and cuts no label of its memory', async ({ page }) => {
  // "GPU · 31,8 GB" and "Andere Ap…" on the page of the running Swift. The model's part is its
  // share of the card ("Modell"), the rest "Andere Apps"; no label is cut.
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/models/strata-swift-1-5-iq3-s');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main).toContainText('Grafikkarte · ');
  await expect(main).not.toContainText('GPU · ');
  for (const label of ['Modell', 'Andere Apps']) {
    const part = main.getByText(label, { exact: true }).first();
    await expect(part).toBeVisible();
    expect(await part.evaluate((element) => element.scrollWidth <= element.clientWidth), label).toBe(true);
  }
  await expect(main.getByText('Belegt', { exact: true })).toHaveCount(0);
});

test('a model page does not count the running model’s system memory as other programs', async ({ page }) => {
  // Beside the running Swift the page of another model read "Grau: andere Programme, 64,4 GB",
  // of which 46,8 GB were Swift’s. The daemon attributes Swift's share, which a switch gives back.
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/models/qwen3-5-2b-q4-k-m');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main).not.toContainText('Grau: belegt');
  // The system memory row is drawn as the card's (WIN-294): head, model, "Andere Apps", no sentence.
  await expect(main).not.toContainText('Grau:');
  await expect(main.getByText('Andere Apps', { exact: true })).toHaveCount(2);
});

test('the model card and the model page say one need, and the page names what is in use', async ({ page }) => {
  // The running Swift read 31,4 + 46,8 GB on its card and "0,0 / Noch nicht zu sagen" on its
  // page (the recommendation's figure follows the same rule, `wizard-recommend.spec.ts`). The page now
  // says the need the card says, and what the card has in use, each named.
  await open(page);
  const swift = cards(page).filter({ has: page.getByRole('heading', { name: 'Swift 1.5 IQ3_S' }) });
  const bar = (await swift.getByRole('img').first().getAttribute('aria-label')) ?? '';
  const [, gpu = '', ram = ''] = /^([\d,]+)\sGB Grafikkarte · ([\d,]+)\sGB Arbeitsspeicher$/.exec(bar) ?? [];
  expect(gpu, bar).not.toBe('');
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/models/strata-swift-1-5-iq3-s');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main).toContainText(`${gpu}${NBSP}GB Grafikkarte · ${ram}${NBSP}GB Arbeitsspeicher`);
  await expect(main).toContainText('Das Modell hält gerade');
  await expect(main).not.toContainText('Noch nicht zu sagen');
});

test('a speed of one short answer is not shown; the measurement on the same hardware is, in both modes', async ({ page }) => {
  // The expert card said "Noch nicht gemessen" beside a measurement of 117.7 tokens/s, and
  // the simple card said "Etwa 118 Tokens pro Sekunde" of one session of 627 tokens.
  const swift = () => cards(page).filter({ has: page.getByRole('heading', { name: 'Swift 1.5 IQ3_S' }) });
  for (const mode of ['simple', 'expert']) {
    await page.goto(`/?scenario=windows&lang=de&mode=${mode}&theme=dark#/models`);
    await ready(page);
    await expect(swift()).toContainText('Tokens/s · gemessen auf gleicher Hardware');
    await expect(swift()).not.toContainText('Noch nicht gemessen');
    await expect(swift()).not.toContainText('Tokens pro Sekunde');
  }
});

test('another model is judged against the card without the running model, which a switch unloads', async ({ page }) => {
  // A 16.5 GB model read "Knapp · jetzt 1,5 GB frei" while Swift ran, its memory counted as
  // other programs'.
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/models/qwen3-5-2b-q4-k-m');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main.getByText('Passt', { exact: true }).first()).toBeVisible();
  await expect(main).not.toContainText('Knapp');
});

test('the memory ladder measures the empty card and says why the model list says less', async ({ page }) => {
  // The ladder judged the whole card and the list what is free now: the page said "fits" beside a
  // list that said "Uses system memory", and nothing said they answer different questions.
  await page.goto('/?scenario=windows&lang=en&mode=simple&theme=dark#/models/qwen3-5-2b-q4-k-m');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main).not.toContainText('Other programs use part of the GPU now');
  await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard: () => Promise<{ models: { models: ({ key: string; fit: Record<string, unknown> | null } & Record<string, unknown>)[] } }>;
      push: (event: unknown) => void;
    };
    const dashboard = await api.dashboard();
    const models = dashboard.models.models.map((row) => (row.key === 'qwen3-5-2b-q4-k-m' && row.fit !== null ? { ...row, fit: { ...row.fit, verdict: 'system_memory' } } : row));
    api.push({ kind: 'dashboard', dashboard: { ...dashboard, models: { ...dashboard.models, models } } });
  });
  await expect(main).toContainText('Other programs use part of the GPU now, so the model list says “Also uses system memory”.');
});

test('the card in use has one name on the start page, the sidebar and the model page', async ({ page }) => {
  // The same 30 GB read "Belegt" in the sidebar, "Nicht zugeordnet" on the start page and
  // "Andere Apps" on the model page. Now the model's share is "Modell" everywhere, the rest
  // "Andere Apps", and nothing is left unnamed.
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/');
  await ready(page);
  await expect(page.getByRole('main')).not.toContainText('Nicht zugeordnet');
  await expect(page.getByRole('main').getByText('Belegt', { exact: true })).toHaveCount(0);
  await expect(page.getByRole('main').getByText('Modell', { exact: true }).first()).toBeVisible();
});

test('a start refused for a missing engine says so in plain words, leads to Engines, and goes when the engine is back', async ({ page }) => {
  // "model `qwen3-5-2b-q4-k-m` backend executable missing or not executable: C:\…" in a toast
  // with nothing to press, which stayed over restarts and page changes.
  await open(page);
  const setRow = (executable: boolean) =>
    page.evaluate(async (value) => {
      const api = Reflect.get(window, 'ibFixture') as {
        dashboard: () => Promise<{ models: { models: ({ key: string } & Record<string, unknown>)[] } }>;
        push: (event: unknown) => void;
      };
      const dashboard = await api.dashboard();
      const models = dashboard.models.models.map((row) => (row.key === 'qwen3-5-2b-q4-k-m' ? { ...row, backend_executable: value } : row));
      api.push({ kind: 'dashboard', dashboard: { ...dashboard, models: { ...dashboard.models, models } } });
    }, executable);
  await setRow(false);
  await refuseNext(page, 'model `qwen3-5-2b-q4-k-m` backend executable missing or not executable: C:/engines/llama-server.exe');
  const qwen = cards(page).filter({ has: page.getByRole('heading', { name: 'Qwen3.5-2B', exact: true }) });
  await qwen.getByRole('button', { name: /^(Laden|Wechseln)/ }).first().click();
  const toast = page.getByRole('status').filter({ hasText: 'ließ sich nicht laden' }).or(page.getByRole('alert').filter({ hasText: 'ließ sich nicht laden' }));
  await expect(toast.first()).toContainText('Die Engine dieses Modells ist auf diesem PC nicht da');
  await expect(toast.first()).not.toContainText('backend executable');
  await expect(toast.first().getByRole('button', { name: 'Engine einrichten' })).toBeVisible();
  await setRow(true);
  await expect(page.getByText('Die Engine dieses Modells ist auf diesem PC nicht da')).toHaveCount(0);
});

test('"Back" of the setup opened from a suggestion returns to the Models screen', async ({ page }) => {
  // It went to step 1 of the first-run setup ("Ein Blick auf diesen PC").
  await open(page);
  const table = page.getByRole('table', { name: 'Empfehlungen für diesen PC' });
  await table.getByRole('button', { name: /einrichten$/ }).first().click();
  await expect(page).toHaveURL(/#\/wizard$/);
  await page.getByRole('button', { name: 'Zurück', exact: true }).click();
  await expect(page).toHaveURL(/#\/models$/);
});

test('a setup the end of the app cut off is said whichever list its pair is on', async ({ page }) => {
  // gpt-oss 20B was set up from "Weitere Engines"; after the restart its record named a job nobody
  // lists, and no row of "Passend für diesen PC" said so.
  await page.addInitScript(() => {
    window.localStorage.setItem('ib.setup.started', JSON.stringify({ job: '1-1-1', pair: 'gpt-oss-20b' }));
  });
  await open(page);
  await expect(page.getByRole('main')).toContainText('Die Einrichtung wurde beim Beenden der App unterbrochen.');
  await expect(page.getByRole('button', { name: /^Einrichtung von .* fortsetzen$/ })).toHaveCount(1);
});

test('the descriptions of "Suitable for this PC" wrap and are never cut off', async ({ page }) => {
  await open(page);
  const summaries = page.getByRole('table', { name: 'Empfehlungen für diesen PC' }).locator('[data-slot="suggestion-summary"]');
  await expect(summaries.first()).toBeVisible();
  for (const summary of await summaries.all()) {
    expect(await summary.evaluate((element) => element.scrollWidth <= element.clientWidth && getComputedStyle(element).textOverflow !== 'ellipsis')).toBe(true);
  }
});

test('the list gives a long format its column, and truncates a longer one with its tooltip (WIN-300)', async ({ page }) => {
  // "MXFP4_MOE" was 9 px wider than its column and touched the size "11,3 GB" beside it.
  const formats: Readonly<Record<string, string>> = { 'qwen3-5-2b-q4-k-m': 'MXFP4_MOE', 'strata-swift-1-5-iq3-s': 'UD-Q4_K_XL-imatrix-long' };
  for (const size of [
    { width: 1280, height: 800 },
    { width: 2384, height: 1200 },
  ]) {
    await page.setViewportSize(size);
    await page.goto(`/?scenario=windows&lang=de&mode=simple&view=list&theme=dark#/models`);
    await ready(page);
    await page.evaluate(async (what) => {
      const api = Reflect.get(window, 'ibFixture') as {
        dashboard: () => Promise<{ models: { models: ({ key: string } & Record<string, unknown>)[] } }>;
        push: (event: unknown) => void;
      };
      const dashboard = await api.dashboard();
      const models = dashboard.models.models.map((row) => (row.key in what ? { ...row, quant: what[row.key] } : row));
      api.push({ kind: 'dashboard', dashboard: { ...dashboard, models: { ...dashboard.models, models } } });
    }, formats);
    for (const format of Object.values(formats)) {
      const badge = page.getByRole('main').getByTitle(format, { exact: true });
      await expect(badge).toBeVisible();
      const box = await badge.evaluate((element) => {
        const cell = element.closest('td');
        const next = cell?.nextElementSibling;
        if (cell === null || !(next instanceof HTMLElement)) throw new Error('the badge stands in no cell of the row');
        const own = element.getBoundingClientRect();
        const room = cell.getBoundingClientRect();
        const padding = Number.parseFloat(getComputedStyle(cell).paddingRight);
        const text = element.querySelector('span');
        return {
          right: own.right,
          roomRight: room.right - padding,
          nextLeft: next.getBoundingClientRect().left + Number.parseFloat(getComputedStyle(next).paddingLeft),
          truncated: text !== null && text.scrollWidth > text.clientWidth,
        };
      });
      expect(box.right, `${format} at ${String(size.width)} px`).toBeLessThanOrEqual(box.roomRight + 0.5);
      expect(box.right, `${format} at ${String(size.width)} px`).toBeLessThan(box.nextLeft);
      // The common long format reads whole; a longer one is cut and says itself in the tooltip.
      expect(box.truncated, `${format} at ${String(size.width)} px`).toBe(format !== 'MXFP4_MOE');
    }
  }
});
