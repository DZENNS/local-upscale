import { expect, test, type Page } from '@playwright/test';
import { openApp } from './app';
import { finishSave, hostCalls, playSave } from './fake-host';
import { ready, withOutputs } from './fixtures';

const folder = '/Users/test/Downloads/LocalSR Studio';
const studio = { studio_layout: true, studio_save_directory: folder, open_output_on_finish: true };
const bar = (page: Page) => page.locator('.status-bar');
const save = (page: Page) => bar(page).getByRole('button', { name: 'Save', exact: true });
const reveal = (page: Page) => bar(page).getByRole('button', { name: /^Show in / });

test('Studio waits for photo completion, then exports only by Save and reveals the saved copy', async ({
  page,
}) => {
  await openApp(page, {
    ...ready,
    running: true,
    saving: { hold: true },
    settings: { ...ready.settings, ...studio },
  });
  await expect(save(page)).toBeDisabled();
  await playSave(page);
  await expect(save(page)).toBeDisabled();
  await finishSave(page);
  await expect(save(page)).toBeEnabled();
  expect(await hostCalls(page, 'save_result_as')).toHaveLength(0);
  expect(await hostCalls(page, 'reveal_result')).toHaveLength(0);
  await expect(bar(page).getByRole('button', { name: 'Open', exact: true })).toHaveCount(0);
  await bar(page).getByRole('button', { name: 'More actions' }).click();
  await expect(bar(page).getByRole('menuitem', { name: 'Open', exact: true })).toHaveCount(0);
  await expect(bar(page).getByRole('menuitem', { name: 'Save as…', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await reveal(page).click();
  expect(await hostCalls(page, 'open_output_directory')).toHaveLength(1);
  await save(page).click();
  await expect.poll(async () => (await hostCalls(page, 'save_result_as')).length).toBe(1);
  expect((await hostCalls(page, 'save_result_as'))[0].args).toMatchObject({
    path: '/fixture/results/job-photo-1.png',
  });
  await expect(bar(page)).toContainText('Saved a copy as');
  await reveal(page).click();
  expect(await hostCalls(page, 'reveal_saved_copy')).toHaveLength(1);
});

test('Studio exports completed video only on click; never opens its internal result', async ({
  page,
}) => {
  await openApp(page, {
    worker: 'ready',
    task: 'video',
    video: true,
    videoSelected: true,
    videoResults: [{ id: 'vid-1', label: 'Real-ESRGAN ×4', fps: 24, duration: 12 }],
    settings: { ...studio },
  });
  await expect(save(page)).toBeEnabled();
  expect(await hostCalls(page, 'save_result_as')).toHaveLength(0);
  await expect(bar(page).getByRole('button', { name: 'Open', exact: true })).toHaveCount(0);
  await page.locator('.foot-output').click();
  await expect(page.locator('#container option[value=sequence]')).toHaveCount(0);
  await expect(page.locator('#container option[value=mp4]')).toHaveCount(1);
  await expect(page.getByText(/Studio exports a single video file/)).toBeVisible();
  await page.keyboard.press('Escape');
  await save(page).click();
  await expect.poll(async () => (await hostCalls(page, 'save_result_as')).length).toBe(1);
  expect(String((await hostCalls(page, 'save_result_as'))[0].args.path)).toMatch(/\.mp4$/);
  expect(await hostCalls(page, 'open_result')).toHaveLength(0);
});

test('Studio export folder is changed in Storage; old Ask preference never prompts at Start', async ({
  page,
}) => {
  const picked = '/Users/test/Pictures/Final';
  await openApp(page, {
    ...ready,
    settings: { ...ready.settings, ...studio, output_location: 'ask' },
    outputPick: picked,
  });
  await expect(save(page)).toBeDisabled();
  await page.locator('.top-settings-btn').click();
  await expect(page.locator('#settings-open-output-finish')).toHaveCount(0);
  await page.getByText('Storage', { exact: true }).first().click();
  await expect(page.getByText('Export folder', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: /Choose export folder/ }).click();
  await expect
    .poll(async () =>
      (await hostCalls(page, 'save_settings')).some((call) =>
        JSON.stringify(call.args).includes(picked),
      ),
    )
    .toBe(true);
  await expect(page.getByText(picked, { exact: true })).toBeVisible();
  expect((await hostCalls(page, 'choose_output_directory'))[0].args).toMatchObject({
    current: folder,
  });
  await page.keyboard.press('Escape');
  await page.locator('.foot-output').click();
  await expect(
    page.getByText('The result stays in private working storage until you click Save.', {
      exact: false,
    }),
  ).toBeVisible();
  await expect(page.locator('#save-to')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await bar(page).getByRole('button', { name: 'Upscale', exact: true }).click();
  await expect.poll(async () => (await hostCalls(page, 'start_jobs')).length).toBe(1);
  expect(await hostCalls(page, 'choose_output_directory')).toHaveLength(1);
  expect(await hostCalls(page, 'save_result_as')).toHaveLength(0);
});

test('ordinary LocalSR retains its original Open and Save as actions', async ({ page }) => {
  await openApp(page, { ...withOutputs, worker: 'ready', finished: true });
  await expect(bar(page).getByRole('button', { name: 'Open', exact: true })).toBeEnabled();
  await expect(save(page)).toHaveCount(0);
  await bar(page).getByRole('button', { name: 'More actions' }).click();
  await expect(bar(page).getByRole('menuitem', { name: 'Save as…', exact: true })).toBeVisible();
});
