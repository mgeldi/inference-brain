import { expect, test } from '@playwright/test';

// The two buttons at the foot of the sidebar: "Unload" parks the model, "Pause" unloads it and keeps
// everything from loading until it is pressed again.

test('unload stops the running model, and there is nothing left to unload', async ({ page }) => {
  await page.goto('/?scenario=ready');
  const controls = page.getByRole('group', { name: 'Model controls' });
  await controls.getByRole('button', { name: 'Unload' }).click();
  await expect(controls.getByRole('button', { name: 'Unload' })).toBeDisabled();
  await expect(controls.getByRole('button', { name: 'Pause' })).toHaveAttribute('aria-pressed', 'false');
});

test('the pause unloads the model, says so, and ends on a second press', async ({ page }) => {
  await page.goto('/?scenario=ready');
  const controls = page.getByRole('group', { name: 'Model controls' });
  const pause = controls.getByRole('button', { name: 'Pause' });
  const sidebar = page.getByRole('complementary', { name: 'Sidebar' });
  await pause.click();
  await expect(pause).toHaveAttribute('aria-pressed', 'true');
  await expect(controls.getByRole('button', { name: 'Unload' })).toBeDisabled();
  await expect(sidebar.getByText(/· paused/)).toBeVisible();
  await expect(page.getByText(/requests are turned away until “Pause”/)).toBeVisible();
  await expect(page.getByText(/The first request wakes it/)).toHaveCount(0);
  await pause.click();
  await expect(pause).toHaveAttribute('aria-pressed', 'false');
  await expect(sidebar.getByText(/· paused/)).toHaveCount(0);
});

for (const width of [1440, 900]) {
  test(`the foot of the sidebar holds its three buttons side by side or stacked at ${width.toString()} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/?scenario=ready&lang=de');
    const sidebar = page.locator('aside').first();
    const outside = await sidebar.evaluate((aside) => {
      const right = aside.getBoundingClientRect().right;
      return [...aside.querySelectorAll('button')].filter((button) => button.getBoundingClientRect().right > right).length;
    });
    expect(outside).toBe(0);
    await expect(sidebar.getByRole('button', { name: 'Entladen' })).toBeVisible();
  });
}
