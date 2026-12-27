import { test, expect } from '@playwright/test';
import { openApp } from './app';
import { hostCalls, finishDownload } from './fake-host';
import { ready } from './fixtures';

test('independent model manager works without a photo and does not change task settings', async ({
  page,
}) => {
  const id = 'realesrgan_x2plus';
  await openApp(page, {
    ...ready,
    photos: 0,
    concurrentDownloads: true,
    settings: { language: 'ru', studio_layout: true },
  });
  const before = (await hostCalls(page, 'save_settings')).length;
  await page.getByRole('button', { name: 'Модели', exact: true }).click();
  const window = page.getByRole('dialog', { name: 'Библиотека моделей' });
  await expect(window).toBeVisible();
  await window.getByRole('searchbox', { name: 'Поиск моделей' }).fill(id);
  await expect(window.locator('.manager-row')).toHaveCount(1);
  await window.getByRole('button', { name: 'Проверить', exact: true }).click();
  await expect
    .poll(async () => (await hostCalls(page, 'verify_model')).map((call) => call.args))
    .toEqual([{ modelId: id }]);
  expect(await hostCalls(page, 'download_model')).toHaveLength(0);
  // A verification result is a separate action from downloading.
  await expect(window.locator('.manager-check')).toBeVisible();
  await window.locator('.manager-bottom .primary').click();
  await expect
    .poll(async () => (await hostCalls(page, 'download_model')).map((call) => call.args))
    .toEqual([{ modelId: id, acceptedTerms: false }]);
  await expect(window.locator('.manager-progress')).toBeVisible();
  await window.locator('.manager-bottom button').click();
  await expect
    .poll(async () => (await hostCalls(page, 'cancel_download')).map((call) => call.args))
    .toEqual([{ modelId: id }]);
  expect((await hostCalls(page, 'save_settings')).length).toBe(before);
  const bounds = await window.boundingBox();
  expect(bounds!.x).toBeGreaterThanOrEqual(0);
  expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(page.viewportSize()!.width);
  await page.keyboard.press('Escape');
  await expect(window).toHaveCount(0);
});

test('downloading another model with an open photo keeps the current task', async ({
  page,
}, testInfo) => {
  const id = 'realesrgan_x2plus';
  await openApp(page, {
    ...ready,
    photos: 1,
    concurrentDownloads: true,
    settings: { ...ready.settings, language: 'ru', studio_layout: true },
  });
  const before = (await hostCalls(page, 'save_settings')).length;
  await page.getByRole('button', { name: 'Модели', exact: true }).click();
  const window = page.getByRole('dialog', { name: 'Библиотека моделей' });
  await expect(window).toBeVisible();
  if (process.env.MODELS_SHOTS)
    await page.screenshot({ path: `../models-${testInfo.project.name}.png` });
  await window.getByRole('searchbox', { name: 'Поиск моделей' }).fill(id);
  await window.locator('.manager-bottom .primary').click();
  await expect(window.locator('.manager-progress')).toBeVisible();
  await finishDownload(page, id);
  await expect(window.locator('.manager-detail-title .manager-status')).toContainText('На диске');
  expect((await hostCalls(page, 'save_settings')).length).toBe(before);
  expect(await hostCalls(page, 'start_jobs')).toHaveLength(0);
  await window.getByRole('button', { name: 'Проверить', exact: true }).click();
  await expect(window.locator('.manager-check')).toContainText('SHA-256 проверена');
  expect(await hostCalls(page, 'download_model')).toHaveLength(1);
});
