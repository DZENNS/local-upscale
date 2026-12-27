import { test, expect } from '@playwright/test';
import { openApp } from './app';
import { hostCalls } from './fake-host';
import { ready } from './fixtures';

test('Studio switches layouts and applies photo adjustments to the source preview', async ({
  page,
}) => {
  await openApp(page, {
    ...ready,
    pairs: true,
    finished: true,
    photos: 3,
    outputs: { 1: [{ id: 'saved', label: 'Photo S' }] },
    settings: { language: 'ru', studio_layout: true },
  });
  await expect(page.locator('.studio')).toBeVisible();
  const viewer = page.locator('.main-area');
  const media = page.locator('.media-pane');
  const v = (await viewer.boundingBox())!;
  const m = (await media.boundingBox())!;
  expect(m.y).toBeGreaterThanOrEqual(v.y + v.height - 1);
  await expect(page.locator('img.result-image')).toBeVisible();
  if (process.env.STUDIO_SHOTS) await page.screenshot({ path: '../../studio.png' });
  await page.getByRole('button', { name: 'Коррекция', exact: true }).click();
  const exposure = page.getByRole('slider', { name: /Экспозиция/ });
  await exposure.press('End');
  await expect(page.locator('canvas.source-image')).toBeVisible();
  if (process.env.STUDIO_SHOTS) await page.screenshot({ path: '../../adjust.png' });
  await page.getByRole('button', { name: 'Сбросить', exact: true }).click();
  await expect(page.locator('canvas.source-image')).toHaveCount(0);
  await page.locator('.top-settings-btn').click();
  await page.getByText('Оформление', { exact: true }).first().click();
  await page.locator('#settings-layout').selectOption('classic');
  await expect(page.locator('.studio')).toHaveCount(0);
});

test('Studio sends the preview settings with the photo job', async ({ page }) => {
  await openApp(page, { ...ready, photos: 1, settings: { language: 'ru', studio_layout: true } });
  await page.getByRole('button', { name: 'Коррекция', exact: true }).click();
  await page.getByRole('slider', { name: /Экспозиция/ }).press('End');
  await expect(page.locator('canvas.source-image')).toBeVisible();
  await page.getByRole('button', { name: 'Обработка', exact: true }).first().click();
  await page.getByRole('button', { name: 'Увеличить', exact: true }).click();
  await expect.poll(async () => (await hostCalls(page, 'start_jobs')).length).toBe(1);
  expect((await hostCalls(page, 'start_jobs'))[0].args).toMatchObject({
    input: { output_format: 'png', ui: { adjustments: { exposure: 200 } } },
  });
});
