import { expect, test, type Page } from '@playwright/test';
import { openApp } from './app';
import { hostCalls } from './fake-host';
import { ready, video } from './fixtures';

const focused = {
  ...ready.settings,
  studio_layout: true,
  studio_save_directory: '/Users/test/Downloads/LocalSR Studio',
  studio_advanced_models: false,
};
const features = [
  ...(ready.features ?? []),
  'image_repair',
  'image_dereflect',
  'image_lowlight',
  'image_faces',
  'image_remove_objects',
  'image_background_removal',
  'image_text',
  'film_grain',
  'image_seedvr2_recover_labs',
  'video_stabilise',
  'video_temporal_denoise',
  'image_edit',
  'video_slow_motion',
  'image_multi_fix',
];
const pane = (page: Page) => page.locator('.enhance-pane');
const row = (page: Page, id: string) => pane(page).locator(`[data-step="${id}"]`);
const kept = [
  'repair',
  'dereflect',
  'lowlight',
  'jpeg',
  'noise',
  'blur',
  'faces',
  'dehalo',
  'sharpen',
  'grain',
];
test('compact photo panel retains exactly requested fix and finish controls, none enabled by default', async ({
  page,
}) => {
  await openApp(page, { ...ready, features, settings: focused, memoryGb: 16 });
  for (const id of kept) {
    await expect(row(page, id), id).toBeVisible();
    await expect(row(page, id).locator('input[type=checkbox]'), id).not.toBeChecked();
  }
  for (const id of ['remove', 'colour', 'text', 'background'])
    await expect(row(page, id)).toHaveCount(0);
  await expect(pane(page).getByRole('radio', { name: 'Edit', exact: true })).toHaveCount(0);
  await expect(pane(page).locator('.recipes-trigger')).toHaveCount(0);
  await expect(pane(page).locator('.foot-plan')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Adjust', exact: true })).toBeVisible();
  expect(await hostCalls(page, 'download_model')).toHaveLength(0);
});
test('full library is opt-in in Labs and restores hidden tools; turning it off restores focus', async ({
  page,
}) => {
  await openApp(page, { ...ready, features, settings: focused, memoryGb: 16 });
  const settings = page.locator('.top-settings-btn');
  await settings.click();
  await page.getByRole('tab', { name: 'Labs', exact: true }).click();
  const full = page.getByRole('switch', { name: 'Full library and advanced tools' });
  await expect(full).not.toBeChecked();
  await full.check();
  await expect
    .poll(async () =>
      (await hostCalls(page, 'save_settings')).some((c) =>
        JSON.stringify(c.args).includes('"studio_advanced_models":true'),
      ),
    )
    .toBe(true);
  await expect(full).toBeChecked();
  await page.keyboard.press('Escape');
  await expect(pane(page).getByRole('radio', { name: 'Edit', exact: true })).toBeVisible();
  await expect(pane(page).locator('.recipes-trigger')).toBeVisible();
  await expect(row(page, 'remove')).toBeVisible();
  await settings.click();
  await page.getByRole('tab', { name: 'Labs', exact: true }).click();
  await full.uncheck();
  await expect(full).not.toBeChecked();
  await page.keyboard.press('Escape');
  await expect(row(page, 'remove')).toHaveCount(0);
  await expect(pane(page).locator('.recipes-trigger')).toHaveCount(0);
});
test('compact manager and presets only offer the host-curated catalog; no automatic download', async ({
  page,
}) => {
  await openApp(page, { ...ready, features, settings: focused, memoryGb: 16 });
  await pane(page).getByRole('radio', { name: 'Best', exact: true }).click();
  await expect
    .poll(async () => JSON.stringify((await hostCalls(page, 'save_settings')).at(-1)?.args))
    .toContain('localsr_best_x4_v1');
  expect(await hostCalls(page, 'download_model')).toHaveLength(0);
  await pane(page).getByRole('button', { name: 'Models', exact: true }).click();
  const modal = page.getByRole('dialog', { name: 'Model library' });
  await expect(modal).toBeVisible();
  const search = modal.getByRole('searchbox');
  await search.fill('winky_v2');
  await expect(modal.locator('.manager-row')).toHaveCount(2);
  await search.fill('seedvr2_recover');
  await expect(modal.locator('.manager-row')).toHaveCount(1);
  await search.fill('kandinsky');
  await expect(modal.locator('.manager-row')).toHaveCount(0);
  expect(await hostCalls(page, 'download_model')).toHaveLength(0);
});
test('video focus hides added frames and audio controls, keeps practical restore and ordinary app remains unchanged', async ({
  page,
}) => {
  await openApp(page, {
    ...video,
    worker: 'ready',
    videoSelected: true,
    features,
    settings: { ...focused },
  });
  for (const id of ['noise', 'blur', 'jpeg', 'temporal_denoise', 'deflicker', 'stabilise'])
    await expect(row(page, id), id).toBeVisible();
  await expect(page.locator('#frame-rate')).toHaveCount(0);
  await expect(row(page, 'audio_denoise')).toHaveCount(0);
  await openApp(page, { ...ready, features, memoryGb: 16 });
  await expect(pane(page).getByRole('radio', { name: 'Edit', exact: true })).toBeVisible();
  await expect(pane(page).locator('.recipes-trigger')).toBeVisible();
  await expect(row(page, 'remove')).toBeVisible();
});

test('Recover remains explicitly enabled and manually selected, never through an ordinary preset', async ({
  page,
}) => {
  await openApp(page, {
    ...ready,
    features,
    devices: 'mac',
    memoryGb: 16,
    videoEngines: ['seedvr2'],
    settings: { ...focused, device_id: 'mps', photo_recover: false, output_scale: 2 },
  });
  const selected = page.locator('.upscale-model-name-text');
  await expect(selected).not.toContainText('Recover');
  await expect(pane(page).getByRole('radio', { name: 'Redraw', exact: true })).toHaveCount(0);
  await page.locator('.top-settings-btn').click();
  await page.getByRole('tab', { name: 'Labs', exact: true }).click();
  await expect(page.getByText(/Recover Q4 is experimental generative redraw/)).toBeVisible();
  const enable = page.getByRole('switch', { name: 'Recover damaged photos' });
  await expect(enable).not.toBeChecked();
  await enable.check();
  await expect(enable).toBeChecked();
  await page.keyboard.press('Escape');
  await expect(selected).not.toContainText('Recover');
  await pane(page).getByRole('radio', { name: 'Best', exact: true }).click();
  await expect(selected).not.toContainText('Recover');
  const redraw = pane(page).getByRole('radio', { name: 'Redraw', exact: true });
  await expect(redraw).toBeEnabled();
  await redraw.click();
  await expect(selected).toContainText('Recover');
  expect(await hostCalls(page, 'download_model')).toHaveLength(0);
  expect(await hostCalls(page, 'start_jobs')).toHaveLength(0);
  await expect(
    pane(page)
      .locator('p.settings-note')
      .filter({ hasText: /Recover Q4 is experimental generative redraw/ }),
  ).toBeVisible();
});
