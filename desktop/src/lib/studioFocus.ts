import type { UiSettings } from './types';

/** Studio is a distinct product; changing its visual layout does not change this policy.
 * The native host supplies its filtered catalog (and enforces the same curation at admission).
 * Ordinary LocalSR and Studio's opt-in extended mode retain their complete controls. */
export function studioFocused(
  settings: Pick<UiSettings, 'studio_save_directory' | 'studio_advanced_models'> | undefined,
): boolean {
  return (
    typeof settings?.studio_save_directory === 'string' && settings.studio_advanced_models !== true
  );
}

const PHOTO_FIXES = new Set(['repair', 'dereflect', 'lowlight', 'jpeg', 'noise', 'blur']);
const VIDEO_FIXES = new Set([
  'jpeg',
  'noise',
  'blur',
  'temporal_denoise',
  'deflicker',
  'stabilise',
]);
const PHOTO_FINISH = new Set(['faces', 'dehalo', 'sharpen', 'grain']);
const VIDEO_FINISH = new Set(['dehalo', 'sharpen']);

/** Keep the exact photo tools requested for Studio; a model or engine capability must
 * still be available before its individual row is offered by the existing UI. */
export function studioFixAllowed(media: 'image' | 'video', id: string): boolean {
  return (media === 'image' ? PHOTO_FIXES : VIDEO_FIXES).has(id);
}
export function studioFinishAllowed(media: 'image' | 'video', id: string): boolean {
  return (media === 'image' ? PHOTO_FINISH : VIDEO_FINISH).has(id);
}

/** The host curates the overall model catalog. Of its classical upscalers,
 * only the two PULSE profiles are offered for processing videos. */
export function studioVideoUpscaler(id: string): boolean {
  return id === 'localsr_quick_x4_v1' || id === 'localsr_best_x4_v1';
}

export const STUDIO_RECOVER = 'seedvr2_recover_3b_q4';
export const STUDIO_LIVE = 'localsr_live_x2_v1';
