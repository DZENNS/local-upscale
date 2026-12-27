import { describe, expect, it } from 'vitest';
import { demoSnapshot } from './demo';
import { managedModels, managerStatus, matchesManagedModel, remainingBytes } from './modelManager';

describe('manager catalog', () => {
  it('flattens the image, video, audio, edit and helper categories without duplicate IDs', () => {
    const snapshot = structuredClone(demoSnapshot());
    const all = [
      ...snapshot.catalog.models,
      ...snapshot.catalog.video_models,
      ...(snapshot.catalog.photo_models ?? []),
      ...(snapshot.catalog.interpolation_models ?? []),
      ...(snapshot.catalog.audio_models ?? []),
      ...(snapshot.catalog.step_downloads ?? []),
      ...snapshot.edit.models,
      ...(snapshot.edit.addons ?? []),
      ...(snapshot.edit.step_models ?? []),
    ];
    const entries = managedModels(snapshot);
    expect(entries.map((entry) => entry.target.model_id).sort()).toEqual(
      [...new Set(all.map((m) => m.model_id))].sort(),
    );
    expect(entries.some((entry) => entry.tasks.includes('audio'))).toBe(true);
    expect(entries.some((entry) => entry.tasks.includes('edit'))).toBe(true);
    expect(entries.some((entry) => entry.tasks.includes('auxiliary'))).toBe(true);
  });

  it('distinguishes installed from verified, missing and corrupt files', () => {
    const snapshot = structuredClone(demoSnapshot());
    const entry = managedModels(snapshot).find(
      (m) => m.target.availability !== 'coming_soon' && m.size > 0,
    )!;
    entry.target.installed = true;
    expect(managerStatus(entry)).toBe('installed');
    const check = {
      model_id: entry.target.model_id,
      status: 'mismatch' as const,
      total_files: 1,
      verified_files: 0,
      missing_files: 0,
      mismatched_files: 1,
      partial_files: 0,
    };
    expect(managerStatus(entry, undefined, undefined, check)).toBe('mismatch');
    expect(managerStatus(entry, undefined, undefined, { ...check, status: 'verified' })).toBe(
      'verified',
    );
    expect(matchesManagedModel(entry, entry.target.model_id, 'all', 'installed', 'verified')).toBe(
      true,
    );
    expect(matchesManagedModel(entry, 'no matches here', 'all', 'all', 'verified')).toBe(false);
    entry.target.installed = false;
    expect(remainingBytes(entry, 0)).toBe(entry.size);
    expect(managerStatus(entry, undefined, undefined, undefined, 1)).toBe('partial');
  });
});
