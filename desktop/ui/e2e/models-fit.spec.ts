import { expect, test, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Models screen shows the fit the daemon served and judges nothing (T-09G2). The ready scenario
// carries the verdicts the daemon's per-engine rules give its catalog (T-09G3), a `does_not_fit`
// among them. The cases the catalog has no row for (a `does_not_fit` on a row whose engine is
// installed and that can still be asked for a launch, an older daemon that serves no verdict, a
// card that moves while the list is held) are published through the fixture the way the shell
// publishes a poll. Screenshots go to target/desktop-shots/models/models-fit-*.png.

type Theme = (typeof THEMES)[number];

/** What the daemon serves for a launch: 40960 + 2048 + 2048 = 44 GiB meant for the card. */
const HUGE = { weights_gpu_mib: 40960, weights_ram_mib: 0, kv_mib: 2048, projector_mib: 0, overhead_mib: 2048 };

interface Served {
  readonly verdict: string;
  readonly split: Readonly<Record<string, number | null>> | null;
}

interface Card {
  readonly gpu_budget_mib: number | null;
  readonly gpu_total_mib: number | null;
  readonly gpu_held_by_model_mib: number | null;
}

interface Publish {
  /** The `fit` each named row carries; a row not named keeps the scenario's. `null` is a daemon with no verdict. */
  readonly fits: Readonly<Record<string, Served | null>>;
  /** The card published beside `gpu`; `undefined` keeps the scenario's. */
  readonly card?: Card | null;
  /** Every row not named loses its `fit` too: the daemon is older than the verdict. */
  readonly older?: boolean;
}

async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/models`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const cards = (page: Page) => page.getByRole('main').getByRole('list').getByRole('listitem');
const card = (page: Page, name: string) => cards(page).filter({ has: page.getByRole('heading', { name }) });
const rows = (page: Page) => page.locator('table').getByRole('row').filter({ has: page.getByRole('cell') });

/** Publishes the scenario's dashboard as the shell would after a poll, with `publish` changed in it. */
async function publish(page: Page, change: Publish): Promise<void> {
  await page.evaluate(async (what) => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard: () => Promise<{ models: { models: { key: string; fit: unknown }[] }; fit_machine: unknown }>;
      push: (event: unknown) => void;
    };
    const dashboard = await api.dashboard();
    const models = dashboard.models.models.map((row) => {
      if (row.key in what.fits) return { ...row, fit: what.fits[row.key] };
      return what.older === true ? { ...row, fit: null } : row;
    });
    const fit_machine = what.card === undefined ? dashboard.fit_machine : what.card;
    api.push({ kind: 'dashboard', dashboard: { ...dashboard, models: { ...dashboard.models, models }, fit_machine } });
  }, change);
}

const CARD: Card = { gpu_budget_mib: 31744, gpu_total_mib: 32768, gpu_held_by_model_mib: 16384 };

/** What a card says of a verdict that does not fit by 13 GB, where the language has words for it (`xx` is the pseudo-locale). */
const WORDS: Readonly<Record<string, string | undefined>> = { en: 'Does not fit · 13 GB too much', de: 'Passt nicht · 13 GB zu viel' };

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`a served does_not_fit in ${theme} and ${lang}: words, bar and glyph, no overflow, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=ready&lang=${lang}`, theme);
      await publish(page, { fits: { 'borealis-27b': { verdict: 'does_not_fit', split: HUGE } }, card: CARD });
      const borealis = card(page, 'Borealis 27B');
      await expect(borealis.locator('svg[data-glyph="failed"]')).toHaveCount(1);
      const words = WORDS[lang];
      if (words !== undefined) await expect(borealis).toContainText(words);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('models', 'models-fit', `cards-${theme}-${lang}`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test.describe('the daemon\'s word is what the page says', () => {
  test('does_not_fit reads out the parts in the bar and says by how much in the list too', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&view=list');
    await publish(page, { fits: { 'borealis-27b': { verdict: 'does_not_fit', split: HUGE } }, card: CARD });
    const borealis = rows(page).filter({ hasText: 'Borealis 27B' });
    await expect(borealis).toContainText('Does not fit · 13 GB too much');
    await expect(borealis.getByRole('img')).toHaveAttribute('aria-label', /31\sGB on the graphics card, 13\sGB do not fit/);
    // the verdict refuses nothing: the switch goes ahead and the memory preflight decides
    await expect(borealis.getByRole('button', { name: /^(Load|Switch)/ })).toBeEnabled();
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models-fit', 'list-dark-en') });
  });

  test('every verdict the daemon has is a different word and glyph', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await publish(page, {
      fits: {
        'borealis-27b': { verdict: 'does_not_fit', split: HUGE },
        'ember-flash': { verdict: 'system_memory', split: { weights_gpu_mib: null, weights_ram_mib: 65536, kv_mib: 1024, projector_mib: 0, overhead_mib: 2048 } },
        'halo-e4b': { verdict: 'unknown', split: null },
      },
      card: CARD,
    });
    await expect(card(page, 'Borealis 27B')).toContainText('Does not fit');
    await expect(card(page, 'Ember Flash')).toContainText(/GB graphics card · [\d.]+\sGB system memory/);
    await expect(card(page, 'Halo E4B')).toContainText('Not judged yet');
    await expect(card(page, 'Aster 35B-A3B')).toContainText(/\d\sGB graphics card/);
    const glyphs = async (name: string): Promise<string[]> =>
      card(page, name).locator('svg[data-glyph]').evaluateAll((svgs) => svgs.map((svg) => svg.getAttribute('data-glyph') ?? ''));
    expect(await glyphs('Borealis 27B')).toContain('failed');
    expect(await glyphs('Ember Flash')).toContain('half');
    expect(await glyphs('Halo E4B')).toContain('none');
    expect(await glyphs('Aster 35B-A3B')).toContain('ready');
  });

  test('a daemon that serves no verdict shows every row as not known, and never a fit it worked out', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await publish(page, { fits: {}, older: true, card: null });
    for (const name of ['Aster 35B-A3B', 'Borealis 27B', 'Dune Scout 17B-16E', 'Ember Flash', 'Halo E4B']) {
      await expect(card(page, name), name).toContainText('Not judged yet');
      await expect(card(page, name).getByRole('img'), name).toHaveAttribute('aria-label', /depends on the launch settings/);
    }
    // The suggestions under the cards carry their own recipe fit; the cards are the models' rows.
    await expect(cards(page).getByText('Fits the graphics card')).toHaveCount(0);
    await expect(cards(page).getByText('Also uses system memory')).toHaveCount(0);
    await expect(cards(page).getByText(/Does not fit/)).toHaveCount(0);
    await expect(card(page, 'Cinder 27B')).toContainText('Engine missing: vLLM is not installed');
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models-fit', 'older-daemon-dark-en') });
  });

  test('the card moves with the poll while the list of models stays the one held', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const fits = { 'borealis-27b': { verdict: 'does_not_fit', split: HUGE } };
    await publish(page, { fits, card: CARD });
    const borealis = card(page, 'Borealis 27B');
    await expect(borealis.getByRole('img')).toHaveAttribute('aria-label', /31\sGB on the graphics card, 13\sGB do not fit/);
    // The same rows, the same verdicts; the card has less to give after another program took 2 GiB.
    await publish(page, { fits, card: { gpu_budget_mib: 29696, gpu_total_mib: 32768, gpu_held_by_model_mib: 2048 } });
    await expect(borealis.getByRole('img')).toHaveAttribute('aria-label', /29\sGB on the graphics card, 15\sGB do not fit/);
    await expect(borealis).toContainText('Does not fit · 15 GB too much');
  });
});
