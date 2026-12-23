import { expect, test, type Locator, type Page } from '@playwright/test';

import { ready, settled } from './helpers.ts';

// A card that cannot start as it is set up says why and offers its ways out, and its sentence names
// exactly the buttons beside it (N1 of build A's acceptance: on a PC without llama.cpp the card
// said "Add it with llama.cpp" and showed only "Remove …"). Home shows a faulted default's reason
// and ways in every state that is about it (N3: a default stopped on purpose in the last session
// showed neither). The faults are written into the fixture's product snapshot, as the product
// service would judge an upgraded catalog. Fixture mode only.

test.use({ viewport: { width: 1280, height: 860 } });

interface Snapshot {
  runtimes: { backend: string }[];
  catalog: { models: { key: string; file_fault: string | null; fault_detail: unknown }[] };
}

/** Rewrites the fixture's product snapshot: `faults` by catalog key, and llama.cpp left out when `withoutLlama`. */
async function fault(page: Page, faults: Record<string, { code: string; detail: unknown }>, withoutLlama: boolean): Promise<void> {
  await page.evaluate(
    async ({ faults: byKey, withoutLlama: noLlama }) => {
      const api = Reflect.get(window, 'ibFixture') as {
        subscribe: (handler: (event: { kind: string; snapshot?: Snapshot }) => void) => () => void;
        push: (event: unknown) => void;
      };
      // The fixture hands a new subscriber its snapshot in the next microtask, the product among it.
      const seen: { product: Snapshot | null } = { product: null };
      const off = api.subscribe((event) => {
        if (event.kind === 'product' && event.snapshot !== undefined) seen.product = event.snapshot;
      });
      await new Promise((resolve) => setTimeout(resolve, 0));
      off();
      const current = seen.product;
      if (current === null) throw new Error('no product snapshot');
      const models = current.catalog.models.map((model) => {
        const found = byKey[model.key];
        return found === undefined ? model : { ...model, file_fault: found.code, fault_detail: found.detail };
      });
      const runtimes = noLlama ? current.runtimes.filter((runtime) => runtime.backend !== 'llama-cpp') : current.runtimes;
      api.push({ kind: 'product', snapshot: { ...current, runtimes, catalog: { ...current.catalog, models } } });
    },
    { faults, withoutLlama },
  );
  await settled(page);
}

async function open(page: Page, scenario: string, path: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${scenario}&theme=dark&lang=en#${path}`);
  await ready(page);
  await settled(page);
}

const main = (page: Page): Locator => page.getByRole('main');

test('a card of a file Strata does not run, on a PC without llama.cpp, sets llama.cpp up first', async ({ page }) => {
  await open(page, 'ready', '/models');
  await fault(page, { 'aster-35b-a3b': { code: 'strata_cannot_run', detail: { reason: 'architecture', architecture: 'gpt-oss' } } }, true);

  await expect(main(page)).toContainText(
    'Does not start: Strata supports Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini and Qwen3.8 Flash Next models; this file is another model (gpt-oss). Set up llama.cpp under “Engines”, then add it with llama.cpp or remove the card',
  );
  const setUp = main(page).getByRole('button', { name: /^Set up llama\.cpp: / });
  await expect(setUp).toHaveCount(1);
  await expect(main(page).getByRole('button', { name: /^Add with llama\.cpp: / })).toHaveCount(0);
  await setUp.click();
  await expect(page).toHaveURL(/#\/engines$/);
});

test('with llama.cpp installed the same card adds the file to it, and says so', async ({ page }) => {
  await open(page, 'ready', '/models');
  await fault(page, { 'aster-35b-a3b': { code: 'strata_cannot_run', detail: { reason: 'architecture', architecture: 'gpt-oss' } } }, false);

  await expect(main(page)).toContainText('this file is another model (gpt-oss). Add it with llama.cpp or remove the card');
  await expect(main(page).getByRole('button', { name: /^Add with llama\.cpp: / })).toHaveCount(1);
  await expect(main(page).getByRole('button', { name: /^Set up llama\.cpp: / })).toHaveCount(0);
});

test('Home shows a faulted default stopped on purpose with its reason and its ways, and no start', async ({ page }) => {
  await open(page, 'stopped-by-user', '/');
  const keys = ['aster-35b-a3b', 'borealis-27b', 'dune-scout-17b', 'ember-flash', 'halo-e4b'];
  await fault(page, Object.fromEntries(keys.map((key) => [key, { code: 'member_missing', detail: { member: 'experts.bin' } }])), false);

  // Home removes no card, so its sentence names no removal.
  // The sentence names the ways drawn beside it: the released model where it is on offer, another folder.
  await expect(main(page)).toContainText(/lacks experts\.bin\. (Set up the released model or choose|Choose) another folder/);
  await expect(main(page)).not.toContainText('remove the card');
  await expect(main(page).getByRole('button', { name: /^Choose another folder …: / })).toHaveCount(1);
  await expect(main(page).getByRole('button', { name: /^Start model$/ })).toHaveCount(0);
});
