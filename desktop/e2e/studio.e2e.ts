import { test, expect, type Page } from '@playwright/test';
import { openApp } from './app';
import { hostCalls } from './fake-host';
import { ready, editBatch } from './fixtures';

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

const adjust = (page: Page) => page.getByRole('button', { name: 'Adjust', exact: true });
const enhance = (page: Page) =>
  page.locator('.studio-panel-switch').getByRole('button', { name: 'Enhance', exact: true });
const exposure = (page: Page) => page.getByRole('slider', { name: /Exposure/ });
const sourceCanvas = (page: Page) => page.locator('canvas.source-image');
const rows = (page: Page) => page.locator('.media-list .media-row .media-select');

// Compare sampled actual browser pixels, not merely the existence of the canvas.
// A source fixture is a same-origin SVG data URI, with a colour gradient and shapes.
async function sourcePixels(page: Page, corrected: boolean): Promise<number[]> {
  return page.locator(corrected ? 'canvas.source-image' : 'img.source-image').evaluate((node) => {
    const canvas = node instanceof HTMLCanvasElement ? node : document.createElement('canvas');
    const context = canvas.getContext('2d')!;
    if (node instanceof HTMLImageElement) {
      canvas.width = node.naturalWidth;
      canvas.height = node.naturalHeight;
      context.drawImage(node, 0, 0);
    }
    const result: number[] = [];
    for (const x of [0.2, 0.5, 0.8]) {
      for (const y of [0.1, 0.4, 0.8]) {
        result.push(
          ...context.getImageData(Math.floor(canvas.width * x), Math.floor(canvas.height * y), 1, 1)
            .data,
        );
      }
    }
    return result;
  });
}

test('all seven adjustments change real source-preview pixels and reset restores original', async ({
  page,
}) => {
  await openApp(page, {
    ...ready,
    photos: 1,
    settings: { ...ready.settings, studio_layout: true },
  });
  await adjust(page).click();
  await expect(page.getByRole('slider')).toHaveCount(7);
  const original = await sourcePixels(page, false);
  for (const name of [
    'Exposure (EV)',
    'Brightness',
    'Shadows',
    'Highlights',
    'Contrast',
    'Warmth',
    'Saturation',
  ]) {
    await page.getByRole('slider', { name, exact: true }).press('End');
    await expect(sourceCanvas(page)).toBeVisible();
    await expect.poll(() => sourcePixels(page, true), { message: name }).not.toEqual(original);
    await page.getByRole('button', { name: 'Reset', exact: true }).click();
    await expect(sourceCanvas(page)).toHaveCount(0);
    expect(await sourcePixels(page, false), name).toEqual(original);
  }
});

test('changing photo clears corrections and does not restore stale values on returning', async ({
  page,
}) => {
  await openApp(page, {
    ...ready,
    photos: 2,
    settings: { ...ready.settings, studio_layout: true },
  });
  await adjust(page).click();
  await exposure(page).press('End');
  await expect(sourceCanvas(page)).toBeVisible();
  for (const index of [1, 0]) {
    await rows(page).nth(index).click();
    await expect(sourceCanvas(page)).toHaveCount(0);
    await adjust(page).click();
    await expect(exposure(page)).toHaveValue('0');
    await expect(page.getByText('Applied to the next photo job. Output: PNG.')).toHaveCount(0);
  }
});

test('batch correction warns about PNG and sends all selected photos and all seven controls', async ({
  page,
}) => {
  await openApp(page, {
    ...ready,
    photos: 3,
    settings: { ...ready.settings, studio_layout: true, output_format: 'jpg' },
  });
  await adjust(page).click();
  for (const slider of await page.getByRole('slider').all()) await slider.press('End');
  await expect(
    page.getByText('Applied to the next photo job. Output: PNG.', { exact: true }),
  ).toBeVisible();
  await enhance(page).click();
  await page.getByRole('button', { name: 'Upscale all 3', exact: true }).click();
  await expect.poll(async () => (await hostCalls(page, 'start_jobs')).length).toBe(1);
  expect((await hostCalls(page, 'start_jobs'))[0].args).toMatchObject({
    input: {
      media_ids: ['photo-1', 'photo-2', 'photo-3'],
      output_format: 'png',
      ui: {
        adjustments: {
          exposure: 200,
          brightness: 100,
          shadows: 100,
          highlights: 100,
          contrast: 100,
          warmth: 100,
          saturation: 100,
        },
      },
    },
  });
});

test('switching from Adjust to Edit hides correction and does not send it to the edit job', async ({
  page,
}) => {
  await openApp(page, {
    ...editBatch,
    photos: 1,
    task: 'upscale',
    features: [...(ready.features ?? []), ...(editBatch.features ?? [])],
    installed: [...(ready.installed ?? []), ...(editBatch.installed ?? [])],
    settings: { ...ready.settings, ...editBatch.settings, studio_layout: true, batch_mode: false },
  });
  await adjust(page).click();
  await exposure(page).press('End');
  await expect(sourceCanvas(page)).toBeVisible();
  await enhance(page).click();
  await page.getByRole('radio', { name: 'Edit', exact: true }).click();
  await expect(adjust(page)).toHaveCount(0);
  await expect(sourceCanvas(page)).toHaveCount(0);
  const notNow = page.getByRole('button', { name: 'Not now', exact: true });
  if (await notNow.isVisible()) await notNow.click();
  await page.getByLabel('What to change', { exact: true }).fill('Make the sky green.');
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  await expect.poll(async () => (await hostCalls(page, 'start_edit')).length).toBe(1);
  expect(JSON.stringify((await hostCalls(page, 'start_edit'))[0].args)).not.toContain(
    'adjustments',
  );
});

test('switching from adjusted photo to video clears correction and hides its controls', async ({
  page,
}) => {
  await openApp(page, {
    ...ready,
    photos: 1,
    video: true,
    videoSelected: false,
    settings: { ...ready.settings, studio_layout: true },
  });
  await adjust(page).click();
  await exposure(page).press('End');
  await expect(sourceCanvas(page)).toBeVisible();
  await rows(page).filter({ hasText: '.mp4' }).click();
  await expect(adjust(page)).toHaveCount(0);
  await expect(sourceCanvas(page)).toHaveCount(0);
  await expect(page.getByRole('slider', { name: /Exposure/ })).toHaveCount(0);
  await rows(page).filter({ hasText: '.jpg' }).click();
  await adjust(page).click();
  await expect(exposure(page)).toHaveValue('0');
  // Adjust once again and launch the video, not the photo.
  await exposure(page).press('End');
  await rows(page).filter({ hasText: '.mp4' }).click();
  await page.getByRole('button', { name: 'Upscale', exact: true }).click();
  await expect.poll(async () => (await hostCalls(page, 'start_jobs')).length).toBe(1);
  const input = (await hostCalls(page, 'start_jobs'))[0].args as { input: Record<string, unknown> };
  expect(input.input).toMatchObject({ task: 'video', media_ids: ['video-1'] });
  expect(JSON.stringify(input)).not.toContain('adjustments');
});
