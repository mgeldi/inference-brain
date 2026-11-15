import { expect, test } from '@playwright/test';

import { overflow, ready, settled, shotPath, watch } from './helpers.ts';

// The public port's refusal of an image for a model that runs with images off is an event
// (`gateway_image_refused`, `?events=image`): it reads in Home's "Recent" card and in Activity, in
// both languages, with a warning icon. Screenshots go to
// target/desktop-shots/activity-image-refused/<screen>-<lang>.png.

const NAME = 'Swift 1.5 IQ3_S';
const WORDS = {
  en: `${NAME} was sent an image it does not read`,
  de: `${NAME} hat ein Bild erhalten, das es nicht liest`,
} as const;

for (const lang of ['en', 'de'] as const) {
  for (const [screen, route] of [['activity', '#/activity'], ['home', '#/']] as const) {
    test(`${screen}: the refused image is a row of its own (${lang})`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await page.emulateMedia({ colorScheme: 'dark' });
      await page.goto(`/?scenario=ready&theme=dark&lang=${lang}&events=image${route}`);
      await ready(page);
      await expect(page.getByText(WORDS[lang]).first()).toBeVisible();
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await settled(page);
      await page.screenshot({ path: shotPath('activity-image-refused', screen, lang) });
      expect(seen.problems).toEqual([]);
    });
  }
}
