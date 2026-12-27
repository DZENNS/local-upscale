import { isComingSoon } from './comingSoon';
import { isIntelMacEdition } from './buildEdition';
import { editDevice, editFitFor } from './editing';
import { formatBytes } from './format';
import { type Translator, translate } from './i18n';
import { modelDescription, modelRole, modelSummary } from './modelCopy';
import { fitFor, fitLabel, isStepModel, displayName } from './plan';
import { photoModelUnavailable } from './photoBundles';
import { videoModelUnavailable } from './videoEngines';
import type {
  AppSnapshot,
  CatalogModel,
  CatalogVideoModel,
  EditModel,
  ModelDownloadStatus,
  ModelVerification,
  UiSettings,
} from './types';

export type ManagedTarget = CatalogModel | CatalogVideoModel | EditModel;
export type ManagerTask =
  'photo' | 'illustration' | 'fix' | 'video' | 'audio' | 'edit' | 'auxiliary';
export type ManagerStatus =
  | 'installed'
  | 'verified'
  | 'missing'
  | 'partial'
  | 'mismatch'
  | 'active'
  | 'failed'
  | 'comingSoon';
type Origin = 'single' | 'photo' | 'video' | 'interpolation' | 'audio' | 'edit' | 'addon' | 'step';
export interface ManagedModel {
  target: ManagedTarget;
  origin: Origin;
  tasks: ManagerTask[];
  name: string;
  description: string;
  summary: string;
  size: number;
}

export const managerTasks: ManagerTask[] = [
  'photo',
  'illustration',
  'fix',
  'video',
  'audio',
  'edit',
  'auxiliary',
];
export const managerStatuses: ManagerStatus[] = [
  'installed',
  'verified',
  'missing',
  'partial',
  'mismatch',
  'active',
  'failed',
  'comingSoon',
];

function singleTasks(model: CatalogModel): ManagerTask[] {
  if (isStepModel(model)) return ['auxiliary'];
  if (model.purposes.includes('face')) return ['fix'];
  if (model.native_scale <= 1) return ['fix', 'video'];
  const tasks: ManagerTask[] = [];
  if (model.purposes.some((p) => ['photo', 'general', 'scans', 'film', 'old_video'].includes(p)))
    tasks.push('photo');
  if (model.purposes.some((p) => ['illustration', 'anime', 'general'].includes(p)))
    tasks.push('illustration');
  if (!tasks.length) tasks.push('photo');
  tasks.push('video');
  return tasks;
}

/** All entries supplied by the host, including optional and multi-file components. Never infer
 * a model from a folder name or drop a model because this computer cannot run it. */
export function managedModels(
  snapshot: Pick<AppSnapshot, 'catalog' | 'edit'>,
  tr: Translator = translate,
): ManagedModel[] {
  const result = new Map<string, ManagedModel>();
  const add = (target: ManagedTarget, origin: Origin, tasks: ManagerTask[]) => {
    if (result.has(target.model_id)) return;
    const name = 'native_scale' in target ? displayName(target) : target.name;
    const quantization = 'quantization' in target ? target.quantization : '';
    const display =
      quantization && !name.toLowerCase().includes(quantization.toLowerCase())
        ? `${name} · ${quantization}`
        : name;
    result.set(target.model_id, {
      target,
      origin,
      tasks,
      name: display,
      description: modelDescription(target, tr),
      summary: 'temporal_window' in target ? modelSummary(target, tr) : modelRole(target, tr),
      size:
        ('native_scale' in target ? target.size_bytes : target.total_size_bytes) ||
        target.expected_size_bytes ||
        0,
    });
  };
  for (const model of snapshot.catalog.models) add(model, 'single', singleTasks(model));
  for (const model of snapshot.catalog.step_downloads ?? []) add(model, 'step', ['auxiliary']);
  for (const model of snapshot.catalog.photo_models ?? []) add(model, 'photo', ['photo']);
  for (const model of snapshot.catalog.video_models) add(model, 'video', ['video']);
  for (const model of snapshot.catalog.interpolation_models ?? [])
    add(model, 'interpolation', ['video', 'auxiliary']);
  for (const model of snapshot.catalog.audio_models ?? []) add(model, 'audio', ['audio', 'video']);
  for (const model of snapshot.edit.models) add(model, 'edit', ['edit']);
  for (const model of snapshot.edit.addons ?? []) add(model, 'addon', ['edit', 'auxiliary']);
  for (const model of snapshot.edit.step_models ?? []) add(model, 'step', ['fix', 'auxiliary']);
  return [...result.values()].sort(
    (a, b) => a.name.localeCompare(b.name) || a.target.model_id.localeCompare(b.target.model_id),
  );
}

export function remainingBytes(entry: ManagedModel, kept = 0): number {
  const { target, size } = entry;
  // Host accounts for family files already present. The kept-byte event is per *download*,
  // so don't subtract a resumable partial from a missing-size figure that already includes it.
  if ('missing_size_bytes' in target && target.missing_size_bytes !== undefined) {
    return Math.max(0, target.missing_size_bytes);
  }
  return target.installed ? 0 : Math.max(0, size - kept);
}

export function managerStatus(
  entry: ManagedModel,
  active?: ModelDownloadStatus,
  error?: string,
  check?: ModelVerification,
  kept = 0,
): ManagerStatus {
  if (active) return 'active';
  if (isComingSoon(entry.target)) return 'comingSoon';
  if (error) return 'failed';
  if (check && check.status !== 'unavailable') return check.status;
  if (entry.target.installed) return 'installed';
  if (kept > 0 || (remainingBytes(entry, kept) > 0 && remainingBytes(entry, kept) < entry.size))
    return 'partial';
  return 'missing';
}

export function matchesManagedModel(
  entry: ManagedModel,
  query: string,
  task: ManagerTask | 'all',
  status: ManagerStatus | 'all',
  current: ManagerStatus,
): boolean {
  const text =
    `${entry.name} ${entry.target.model_id} ${entry.summary} ${entry.description}`.toLocaleLowerCase();
  return (
    (task === 'all' || entry.tasks.includes(task)) &&
    (status === 'all' ||
      status === current ||
      (status === 'installed' && current === 'verified')) &&
    query
      .trim()
      .toLocaleLowerCase()
      .split(/\s+/)
      .every((part) => text.includes(part))
  );
}

export function managerRequirements(
  entry: ManagedModel,
  tr: Translator = translate,
  locale?: string,
): string {
  const model = entry.target;
  const gib = 1024 ** 3;
  if (entry.origin === 'audio') return tr('modelLibrary.audio.memoryValue');
  if ('vram_estimate_mb' in model)
    return model.vram_estimate_mb > 0
      ? formatBytes(model.vram_estimate_mb * 1024 ** 2, undefined, locale)
      : tr('modelLibrary.memory.notEstimated');
  const limits: string[] = [];
  if (model.min_unified_memory_gb > 0)
    limits.push(
      tr('modelManager.memory.unified', {
        size: formatBytes(model.min_unified_memory_gb * gib, undefined, locale),
      }),
    );
  if (model.min_vram_gb > 0)
    limits.push(
      tr('modelManager.memory.vram', {
        size: formatBytes(model.min_vram_gb * gib, undefined, locale),
      }),
    );
  return limits.length ? limits.join(' · ') : tr('modelLibrary.memory.notEstimated');
}

export function managerCompatibility(
  entry: ManagedModel,
  snapshot: AppSnapshot,
  settings: UiSettings,
  tr: Translator = translate,
): string {
  const model = entry.target;
  if (isComingSoon(model)) return tr('modelLibrary.comingSoon.heading');
  const device = snapshot.capabilities.devices.find((item) => item.id === settings.device_id);
  if (!snapshot.engine) return tr('modelManager.compat.runtimeUnavailable');
  if (!device) return tr('modelManager.compat.unknown');
  if (entry.origin === 'audio') return 'CPU · ONNX Runtime';
  if (entry.origin === 'addon') return tr('modelManager.compat.addon');
  if ('native_scale' in model)
    return fitLabel(fitFor(model, device), tr) || tr('modelManager.compat.unknown');
  if ('temporal_window' in model) {
    if (entry.origin === 'video') {
      return (
        videoModelUnavailable(
          model,
          snapshot.engine,
          snapshot.capabilities,
          device.id,
          tr,
          isIntelMacEdition(snapshot.build),
        )?.reason ?? tr('modelManager.compat.estimate')
      );
    }
    if (entry.origin === 'photo') {
      return (
        photoModelUnavailable(
          model,
          snapshot.engine,
          snapshot.capabilities,
          device.id,
          {
            intelMac: isIntelMacEdition(snapshot.build),
          },
          tr,
        )?.reason ?? tr('modelManager.compat.estimate')
      );
    }
    return tr('modelManager.compat.unknown');
  }
  // An add-on needs its family; a step model uses a separate runtime. Do not promise edit fit.
  if (entry.origin !== 'edit') return tr('modelManager.compat.unknown');
  if (!snapshot.edit.runtime_path) return tr('modelManager.compat.runtimeUnavailable');
  return (
    fitLabel(
      editFitFor(model, snapshot.capabilities, editDevice(snapshot.capabilities, settings)),
      tr,
    ) || tr('modelManager.compat.unknown')
  );
}
