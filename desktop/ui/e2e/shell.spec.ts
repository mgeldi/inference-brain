import { expect, test } from '@playwright/test';

import { LANGS, SCENARIO_NAMES, THEMES, parseFixtureOptions } from '../src/api/fixtureOptions.ts';
import { fixtureUrl, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The page of the fixture build, for every scenario x theme x language: it loads without a console
// warning or error, makes no request outside its origin, does not overflow at the two window sizes
// that matter, and has no serious or critical accessibility violation. Screenshots go to
// target/desktop-shots/shell/ for review (`shell-<scenario>-<theme>-<lang>.png` at 1440 x 900 and
// `...-small.png` at 800 x 520); nothing is compared pixel by pixel. The states of the shell itself
// (palette, banner, menu, keys) are in shell-states.spec.ts.
for (const scenario of SCENARIO_NAMES) {
  for (const theme of THEMES) {
    for (const lang of LANGS) {
      test(`${scenario} in ${theme} and ${lang} loads clean`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await page.emulateMedia({ colorScheme: theme });
        await page.goto(fixtureUrl(parseFixtureOptions(`?scenario=${scenario}&theme=${theme}&lang=${lang}`)));
        await ready(page);

        await expect(page.locator('html')).toHaveAttribute('data-scenario', scenario);
        await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
        await expect(page.locator('html')).toHaveAttribute('data-locale', lang);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        await page.screenshot({ path: shotPath('shell', 'shell', `${scenario}-${theme}-${lang}`) });

        await page.setViewportSize({ width: 800, height: 520 });
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        // The colours of the card and the nav still run their 120 ms transition after the resize.
        await settled(page);
        await page.screenshot({ path: shotPath('shell', 'shell', `${scenario}-${theme}-${lang}-small`) });

        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }
}

for (const theme of THEMES) {
  test(`the shell draws in the ${theme} theme and loads both fonts`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await page.emulateMedia({ colorScheme: theme });
    await page.goto('/');
    await ready(page);
    // Load every declared face now: the mono face is only used once the palette opens.
    const faces = await page.evaluate(async () => {
      const loaded = await Promise.all([...document.fonts].map((face) => face.load()));
      return loaded.map((face) => `${face.family} ${face.status}`);
    });

    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    expect(faces).toEqual(['Inter loaded', 'Geist Mono loaded']);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}
