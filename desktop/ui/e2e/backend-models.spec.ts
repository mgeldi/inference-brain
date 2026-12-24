import { expect, test, type Page } from '@playwright/test';

import type { ProductSnapshot } from '../src/api/types.ts';
import { overflow, ready, sentCalls, seriousViolations, settled, shotPath, slowCalls, watch } from './helpers.ts';

interface Fixture {
  productSnapshot(): Promise<ProductSnapshot>;
  push(event: { kind: 'product'; snapshot: ProductSnapshot }): void;
}

async function engines(page: Page, baseURL: string, scenario = 'ready', lang = 'en', pairs = 'card32') {
  const seen = await watch(page, baseURL);
  await page.goto(`/?scenario=${scenario}&hf=fast&lang=${lang}&pairs=${pairs}#/engines`);
  await ready(page);
  await slowCalls(page, 0);
  return seen;
}

function catalog(page: Page) {
  return page.getByRole('region', { name: 'Model catalog', exact: true });
}

function added(page: Page) {
  return page.getByRole('region', { name: 'Added models', exact: true });
}

test('Models opens the selected backend catalog without contacting the Hub', async ({ page }) => {
  await page.goto('/?scenario=ready&lang=en#/models');
  await ready(page);
  await slowCalls(page, 0);
  await page.getByRole('button', { name: 'Browse by engine' }).click();
  await page.getByRole('menuitem', { name: 'Basalt', exact: true }).click();
  await expect(page).toHaveURL(/#\/engines\/basalt\/models$/u);
  await expect(catalog(page).getByRole('heading', { name: 'Qwen3.8 Flash-Next', exact: true })).toBeVisible();
  expect(await sentCalls(page)).not.toContainEqual(expect.objectContaining({ action: 'search_models' }));
  await settled(page);
  await page.screenshot({ path: shotPath('backend-catalog', 'basalt', 'desktop') });
});

test('the Engines page opens the Basalt catalog and downloads the selected quant for Basalt', async ({ page, baseURL }) => {
  const seen = await engines(page, baseURL ?? '');
  await page.evaluate(async () => {
    const fixture = Reflect.get(window, 'ibFixture') as Fixture;
    const snapshot = await fixture.productSnapshot();
    const sibling = snapshot.runtimes.find((runtime) => runtime.backend === 'llama-cpp');
    if (!sibling) throw new Error('fixture needs an installed runtime');
    const basalt = { ...sibling, id: 'basalt-local', backend: 'basalt', label: 'Basalt', version: '0.6.0' };
    fixture.push({ kind: 'product', snapshot: { ...snapshot, runtimes: [...snapshot.runtimes, basalt] } });
  });
  await page.getByRole('link', { name: 'Models for Basalt' }).click();
  await expect(page).toHaveURL(/#\/engines\/basalt\/models$/u);
  await expect(page.getByRole('heading', { level: 1, name: 'Models for Basalt' })).toBeVisible();
  const row = catalog(page).getByRole('listitem').filter({ hasText: 'Gemma-4-12B-it-F8.basalt' });
  await expect(row).toContainText('FP8');
  expect(await sentCalls(page)).not.toContainEqual(expect.objectContaining({ action: 'download_model' }));
  await row.getByRole('button', { name: 'Add model' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('Gemma-4-12B-it-F8.basalt', { exact: true })).toBeVisible();
  await expect(dialog.getByRole('radio')).toHaveCount(0);
  await expect(dialog.getByRole('searchbox')).toHaveCount(0);
  expect(await sentCalls(page)).not.toContainEqual(expect.objectContaining({ action: 'download_model' }));
  await dialog.getByRole('button', { name: /^Download( |$)/u }).click();
  await expect.poll(() => sentCalls(page)).toContainEqual(expect.objectContaining({
    action: 'download_model',
    repo: 'jesdga/Gemma-4-Basalt',
    file: 'Gemma-4-12B-it-F8.basalt',
    add: expect.objectContaining({ backend: 'basalt', runtime_id: 'basalt-local' }),
  }));
  await expect.poll(() => page.evaluate(async () => {
    const fixture = Reflect.get(window, 'ibFixture') as Fixture;
    const result = await fixture.productSnapshot();
    return result.catalog.models.find((model) => model.model_ref === 'jesdga/Gemma-4-Basalt')?.backend;
  })).toBe('basalt');
  expect(seen.foreign).toEqual([]);
});

test('a missing Basalt runtime still exposes its recommended packs without starting a download', async ({ page, baseURL }) => {
  const seen = await engines(page, baseURL ?? '');
  await page.getByRole('link', { name: 'Models for Basalt' }).click();
  const row = catalog(page).getByRole('listitem').filter({ hasText: 'Gemma-4-12B-it-F8.basalt' });
  await expect(row).toContainText('Upstream recommendation');
  await expect(row.getByRole('link', { name: 'Upstream recommendation' })).toHaveAttribute('href', /jesdga95\/basalt\/blob\/v0\.11\.0\/docs\/models\/gemma4\.md/u);
  await expect(row.getByRole('button', { name: 'Add model' })).toBeDisabled();
  await expect(catalog(page).getByText(/Install or adopt Basalt/u)).toHaveCount(1);
  await expect(catalog(page).getByRole('link', { name: 'Manage Basalt' })).toBeVisible();
  expect(await sentCalls(page)).not.toContainEqual(expect.objectContaining({ action: 'download_model' }));
  expect(seen.foreign).toEqual([]);
});

test('one GGUF registered for llama.cpp stays available to Strata', async ({ page, baseURL }) => {
  const seen = await engines(page, baseURL ?? '');
  await page.evaluate(async () => {
    const fixture = Reflect.get(window, 'ibFixture') as Fixture;
    const snapshot = await fixture.productSnapshot();
    const example = snapshot.catalog.models[0];
    if (!example) throw new Error('fixture needs one catalog row');
    const repo = 'unsloth/Inkling-2-Mini-GGUF';
    const file = 'Inkling-2-Mini-UD-Q4_K_XL.gguf';
    const runtime = snapshot.runtimes.find((entry) => entry.backend === 'strata');
    if (!runtime) throw new Error('fixture needs a Strata runtime');
    const current = { ...runtime, id: 'strata-current', backend: 'strata', version: '0.1.84', ownership: 'managed' as const };
    const row = {
      ...example, key: 'inkling-on-llama', display_name: 'My Inkling on llama.cpp', backend: 'llama-cpp',
      runtime_id: 'llama-cpp-b13677', model_ref: repo, artifact: `/models/${repo}/${file}`,
      fields: { source: { repo, files: [file] } }, available: true, files: [],
    };
    fixture.push({ kind: 'product', snapshot: { ...snapshot, runtimes: [...snapshot.runtimes.filter((entry) => entry.backend !== 'strata'), current], catalog: { ...snapshot.catalog, models: [...snapshot.catalog.models, row] } } });
  });
  await page.getByRole('link', { name: 'Models for llama.cpp' }).click();
  await expect(added(page).getByRole('link', { name: 'My Inkling on llama.cpp' })).toBeVisible();
  await page.goBack();
  await page.getByRole('link', { name: 'Models for Strata', exact: true }).click();
  await expect(added(page).getByText('My Inkling on llama.cpp')).toHaveCount(0);
  const shared = catalog(page).getByRole('listitem').filter({ has: page.getByRole('heading', { level: 3, name: 'Inkling 2 Mini', exact: true }) });
  await shared.getByRole('combobox').click();
  await page.getByRole('option', { name: 'UD-Q4_K_XL', exact: true }).click();
  await expect(shared).toContainText('Inkling-2-Mini-UD-Q4_K_XL.gguf');
  await shared.getByRole('button', { name: 'Add model' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Add existing file' }).click();
  await expect.poll(() => sentCalls(page)).toContainEqual(expect.objectContaining({
    action: 'register_backend_model',
    draft: expect.objectContaining({
      backend: 'strata', runtime_id: 'strata-current',
      artifact: '/models/unsloth/Inkling-2-Mini-GGUF/Inkling-2-Mini-UD-Q4_K_XL.gguf',
    }),
  }));
  await expect(dialog).toBeHidden();
  await expect.poll(() => page.evaluate(async () => {
    const snapshot = await (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot();
    return snapshot.catalog.models.filter((row) => row.model_ref === 'unsloth/Inkling-2-Mini-GGUF').map((row) => row.backend).sort();
  })).toEqual(['llama-cpp', 'strata']);
  await shared.getByRole('combobox').click();
  await expect(page.getByRole('option', { name: 'UD-Q4_K_XL', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');
  expect(await sentCalls(page)).not.toContainEqual(expect.objectContaining({ action: 'download_model' }));
  expect(seen.foreign).toEqual([]);
});

test('the vLLM catalog registers the selected reference and opens its management page', async ({ page, baseURL }) => {
  const seen = await engines(page, baseURL ?? '', 'notel');
  await page.getByRole('link', { name: 'Models for vLLM' }).click();
  const model = catalog(page).getByRole('listitem').filter({ hasText: 'LiquidAI/LFM3-1.7B' });
  await model.getByRole('button', { name: 'Add model' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('textbox', { name: 'Hugging Face model ID' })).toHaveValue('LiquidAI/LFM3-1.7B');
  await dialog.getByRole('button', { name: 'Add model' }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => sentCalls(page)).toContainEqual(expect.objectContaining({
    action: 'register_model',
    draft: expect.objectContaining({ backend: 'vllm', model_ref: 'LiquidAI/LFM3-1.7B', artifact: '' }),
  }));
  const link = added(page).getByRole('link', { name: 'LFM3 1.7B' });
  await expect(link).toBeVisible();
  await link.click();
  await expect(page).toHaveURL(/#\/models\/lfm3-1-7b$/u);
  expect(await sentCalls(page)).not.toContainEqual(expect.objectContaining({ action: 'download_model' }));
  expect(seen.foreign).toEqual([]);
});

test('reviewing a placed Strata recipe takes the selected quant into the normal setup wizard', async ({ page, baseURL }) => {
  const seen = await engines(page, baseURL ?? '', 'ready', 'en', 'rtx4090');
  await page.getByRole('link', { name: 'Models for Strata', exact: true }).click();
  const swift = catalog(page).getByRole('listitem').filter({ has: page.getByRole('heading', { level: 3, name: 'Swift 1.5' }) });
  await swift.getByRole('combobox').click();
  await page.getByRole('option', { name: 'IQ2_XS', exact: true }).click();
  await swift.getByRole('button', { name: 'Review setup' }).click();
  await expect(page).toHaveURL(/#\/wizard$/u);
  await expect(page.getByRole('radio', { checked: true }).filter({ hasText: 'Swift 1.5 IQ2_XS' })).toBeVisible();
  expect(await sentCalls(page)).not.toContainEqual(expect.objectContaining({ action: 'setup_pair' }));
  expect(seen.foreign).toEqual([]);
});

test('archived and unavailable models keep their management links and status', async ({ page, baseURL }) => {
  const seen = await engines(page, baseURL ?? '', 'archived');
  await page.getByRole('link', { name: 'Models for llama.cpp' }).click();
  const archived = added(page).getByRole('link', { name: /Iron 9B/u });
  await expect(archived).toContainText('Archived');
  await expect(added(page).getByRole('link', { name: /Onyx 9B/u })).toContainText('Unavailable');
  await archived.click();
  await expect(page).toHaveURL(/#\/models\/iron-9b$/u);
  expect(seen.foreign).toEqual([]);
});

test('the German catalog is reachable from the engine family', async ({ page, baseURL }) => {
  const seen = await engines(page, baseURL ?? '', 'ready', 'de');
  await page.getByRole('link', { name: 'Modelle für Strata', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Modelle für Strata' })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Modellkatalog' })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Hinzugefügte Modelle' })).toBeVisible();
  const quants = page.getByRole('combobox', { name: 'Quantisierung für Qwen3.8 Flash-Next', exact: true }).first();
  await quants.click();
  await page.getByRole('option', { name: 'IQ3_S', exact: true }).click();
  await expect(page.getByText('IQ3_S/Qwen3.8-Flash-Next-GSQ-RCO-IQ3_S-00001-of-00002.gguf', { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 800, height: 520 });
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expect(page.getByRole('listbox')).toHaveCount(0);
  await settled(page);
  expect(await seriousViolations(page)).toEqual([]);
  expect(seen.foreign).toEqual([]);
});
