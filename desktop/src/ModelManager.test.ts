// @vitest-environment jsdom
import { cleanup, render, screen, within, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ModelManager from './ModelManager.svelte';
import { demoSnapshot } from './lib/demo';
import type { ModelVerification } from './lib/types';

afterEach(cleanup);

function fixture() {
  const snapshot = structuredClone(demoSnapshot());
  const model = snapshot.catalog.models.find(
    (m) => m.automated_download_allowed && m.availability !== 'coming_soon',
  )!;
  const first = {
    ...model,
    model_id: 'studio-manager-alpha',
    name: 'Alpha manager',
    display_name: 'Alpha manager',
    installed: true,
    terms_acceptance_required: true,
  };
  const second = {
    ...model,
    model_id: 'studio-manager-beta',
    name: 'Beta manager',
    display_name: 'Beta manager',
    installed: false,
    terms_acceptance_required: true,
  };
  snapshot.catalog.models = [first, second];
  snapshot.catalog.video_models = [];
  snapshot.catalog.photo_models = [];
  snapshot.catalog.interpolation_models = [];
  snapshot.catalog.audio_models = [];
  snapshot.catalog.step_downloads = [];
  snapshot.edit.models = [];
  snapshot.edit.addons = [];
  snapshot.edit.step_models = [];
  snapshot.media = [];
  const check: ModelVerification = {
    model_id: first.model_id,
    status: 'mismatch',
    total_files: 1,
    verified_files: 0,
    missing_files: 0,
    mismatched_files: 1,
    partial_files: 0,
  };
  const verify = vi.fn(async () => check);
  const download = vi.fn(async () => {});
  const cancelDownload = vi.fn(async () => {});
  const props = {
    snapshot,
    settings: snapshot.settings,
    close: vi.fn(),
    verify,
    download,
    cancelDownload,
    openLicense: vi.fn(async () => {}),
    openSource: vi.fn(async () => {}),
    chooseModelFolder: vi.fn(async () => {}),
    resetModelFolder: vi.fn(async () => {}),
  };
  return { props, first, second, check, verify, download, cancelDownload };
}

describe('standalone model manager', () => {
  it('searches and filters even without media; checking is read-only and update needs consent', async () => {
    const { props, first, second, verify, download } = fixture();
    const settings = structuredClone(props.snapshot.settings);
    const user = userEvent.setup();
    render(ModelManager, { props });
    const dialog = screen.getByRole('dialog', { name: 'Model library' });
    const search = within(dialog).getByRole('searchbox', { name: 'Search models' });
    await user.type(search, 'studio-manager-alpha');
    expect(within(dialog).queryByRole('button', { name: /Beta manager/ })).toBeNull();
    await user.click(within(dialog).getByRole('button', { name: 'Verify' }));
    await waitFor(() => expect(verify).toHaveBeenCalledWith(first.model_id));
    expect(download).not.toHaveBeenCalled();
    await waitFor(() =>
      expect(within(dialog).getAllByText('Update or re-download required').length).toBeGreaterThan(
        0,
      ),
    );
    const update = within(dialog).getByRole('button', { name: 'Update / repair' });
    expect((update as HTMLButtonElement).disabled).toBe(true);
    await user.click(within(dialog).getByRole('checkbox'));
    expect((update as HTMLButtonElement).disabled).toBe(false);
    await user.click(update);
    expect(download).toHaveBeenCalledWith(first, true);
    await user.clear(search);
    await user.type(search, second.model_id);
    const fresh = within(dialog).getByRole('button', { name: 'Download' });
    expect((fresh as HTMLButtonElement).disabled).toBe(true);
    expect(props.snapshot.settings).toEqual(settings);
  });

  it('lets the user cancel an active download and filter by active state', async () => {
    const { props, second, cancelDownload } = fixture();
    const user = userEvent.setup();
    render(ModelManager, {
      props: {
        ...props,
        downloads: [
          {
            model_id: second.model_id,
            status: 'downloading',
            progress: 31,
            total_bytes: 100,
            downloaded_bytes: 31,
          },
        ],
      },
    });
    const dialog = screen.getByRole('dialog', { name: 'Model library' });
    await user.selectOptions(within(dialog).getByRole('combobox', { name: 'Status' }), 'active');
    expect(within(dialog).queryByRole('button', { name: /Alpha manager/ })).toBeNull();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel Beta manager download' }));
    expect(cancelDownload).toHaveBeenCalledWith(second.model_id);
  });
});
