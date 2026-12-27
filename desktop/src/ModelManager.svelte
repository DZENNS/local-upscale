<script lang="ts">
  import { studioFocused, studioVideoUpscaler } from './lib/studioFocus';
  import Dialog from './Dialog.svelte';
  import { tick } from 'svelte';
  import InlineMessage from './InlineMessage.svelte';
  import Progress from './Progress.svelte';
  import { activeLocale, t } from './lib/i18n';
  import { formatBytes } from './lib/format';
  import { isComingSoon } from './lib/comingSoon';
  import { progressBytes, downloadFailureText, type DownloadFailure } from './lib/downloadProgress';
  import { plainError } from './lib/plainError';
  import { formatActionErrorLine, type ActionError } from './lib/actionError';
  import {
    managedModels,
    managerCompatibility,
    managerRequirements,
    managerStatus,
    managerTasks,
    managerStatuses,
    matchesManagedModel,
    remainingBytes,
    type ManagedModel,
    type ManagedTarget,
    type ManagerTask,
    type ManagerStatus,
  } from './lib/modelManager';
  import type {
    AppSnapshot,
    UiSettings,
    ModelDownloadStatus,
    ModelVerification,
  } from './lib/types';

  export let snapshot: AppSnapshot;
  export let settings: UiSettings;
  export let downloads: ModelDownloadStatus[] = [];
  export let downloadErrors: Readonly<Record<string, string>> = {};
  export let downloadFailures: Readonly<Record<string, DownloadFailure>> = {};
  export let downloadDetails: Readonly<Record<string, string>> = {};
  export let keptDownloadBytes: Readonly<Record<string, number>> = {};
  export let busy = false;
  export let offline = false;
  export let close: () => void;
  export let verify: (id: string) => Promise<ModelVerification>;
  export let download: (model: ManagedTarget, accepted: boolean) => Promise<void>;
  export let cancelDownload: (id: string) => Promise<void>;
  export let openLicense: (id: string, part?: string) => Promise<void>;
  export let openSource: (id: string) => Promise<void>;
  export let chooseModelFolder: () => Promise<void>;
  export let resetModelFolder: () => Promise<void>;
  export let actionError: ActionError | null = null;
  export let onShowErrorDetails: ((error: ActionError) => void) | undefined = undefined;

  let listEl: HTMLElement;
  let query = '';
  let task: ManagerTask | 'all' = 'all';
  let filter: ManagerStatus | 'all' = 'all';
  let selectedId = '';
  let accepted: Record<string, boolean> = {};
  let checks: Record<string, ModelVerification> = {};
  let checkErrors: Record<string, string> = {};
  let checking = '';
  let starting: Record<string, boolean> = {};
  let revision = '';

  $: entries = managedModels(snapshot, $t).map((entry) =>
    studioFocused(settings)
      ? {
          ...entry,
          tasks: entry.tasks.filter(
            (item) =>
              item !== 'illustration' &&
              (item !== 'video' ||
                entry.origin !== 'single' ||
                !('native_scale' in entry.target) ||
                entry.target.native_scale <= 1 ||
                studioVideoUpscaler(entry.target.model_id)),
          ),
        }
      : entry,
  );
  $: byDownload = new Map(downloads.map((item) => [item.model_id, item]));
  // A different catalogue/folder or a download can change shared files of multiple bundles.
  // Never reuse a previous hash verdict for those files. In-flight verdicts are also ignored.
  $: forgetStale(
    `${snapshot.catalog.catalog_revision}|${settings.model_directory ?? ''}|${snapshot.default_model_directory ?? ''}|${downloads
      .map((item) => item.model_id)
      .sort()
      .join(',')}`,
  );
  function forgetStale(key: string) {
    if (revision !== key) {
      revision = key;
      checks = {};
      checkErrors = {};
    }
  }

  $: statusOf = (entry: ManagedModel) =>
    managerStatus(
      entry,
      byDownload.get(entry.target.model_id),
      downloadErrors[entry.target.model_id],
      checks[entry.target.model_id],
      keptDownloadBytes[entry.target.model_id] ?? 0,
    );
  $: visible = entries.filter((entry) =>
    matchesManagedModel(entry, query, task, filter, statusOf(entry)),
  );
  $: if (!visible.some((entry) => entry.target.model_id === selectedId))
    selectedId = visible[0]?.target.model_id ?? '';
  $: selected = visible.find((entry) => entry.target.model_id === selectedId);
  $: fmt = (bytes: number) => (bytes > 0 ? formatBytes(bytes, undefined, $activeLocale) : '—');
  $: busyDownload = (model: ManagedTarget) =>
    Boolean(starting[model.model_id] || byDownload.has(model.model_id));
  const statusKeys = {
    installed: 'modelManager.status.installed',
    verified: 'modelManager.status.verified',
    missing: 'modelManager.status.missing',
    partial: 'modelManager.status.partial',
    mismatch: 'modelManager.status.mismatch',
    active: 'modelManager.status.active',
    failed: 'modelManager.status.failed',
    comingSoon: 'modelManager.status.comingSoon',
  } as const;
  const taskKeys = {
    photo: 'modelManager.task.photo',
    illustration: 'modelManager.task.illustration',
    fix: 'modelManager.task.fix',
    video: 'modelManager.task.video',
    audio: 'modelManager.task.audio',
    edit: 'modelManager.task.edit',
    auxiliary: 'modelManager.task.auxiliary',
  } as const;
  $: statusLabel = (status: ManagerStatus) => $t(statusKeys[status]);
  $: taskLabel = (task: ManagerTask) => $t(taskKeys[task]);
  async function rowKey(event: KeyboardEvent, index: number) {
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const next =
      event.key === 'Home'
        ? 0
        : event.key === 'End'
          ? visible.length - 1
          : Math.max(0, Math.min(visible.length - 1, index + (event.key === 'ArrowDown' ? 1 : -1)));
    if (!visible[next]) return;
    selectedId = visible[next].target.model_id;
    await tick();
    const button = listEl?.querySelectorAll<HTMLButtonElement>('.manager-row')[next];
    button?.focus();
    button?.scrollIntoView?.({ block: 'nearest' });
  }
  $: rowLabel = (entry: ManagedModel) => {
    const id = entry.target.model_id;
    const dl = byDownload.get(id);
    return checking === id
      ? $t('modelManager.check.running')
      : dl?.status === 'queued'
        ? $t('modelLibrary.download.waiting')
        : dl
          ? $t('modelLibrary.download.downloadingPercent', { percent: Math.round(dl.progress) })
          : statusLabel(statusOf(entry));
  };
  function needsTerms(model: ManagedTarget): boolean {
    return (
      model.terms_acceptance_required ||
      (!model.automated_download_allowed && 'native_scale' in model)
    );
  }
  function termsLabel(model: ManagedTarget): string {
    if (!model.automated_download_allowed && 'native_scale' in model)
      return $t('modelLibrary.terms.acceptUnresolved');
    if ('quantization' in model)
      return model.family === 'flux-3-image-klein'
        ? $t('modelLibrary.terms.acceptEditAup', { license: model.license_name })
        : $t('modelLibrary.terms.acceptEditGeneric', { license: model.license_name });
    return $t('modelLibrary.terms.acceptModel');
  }
  async function check(entry: ManagedModel) {
    const id = entry.target.model_id;
    if (
      checking ||
      busy ||
      busyDownload(entry.target) ||
      isComingSoon(entry.target) ||
      snapshot.model_directory_missing
    )
      return;
    checking = id;
    const before = revision;
    checkErrors = { ...checkErrors, [id]: '' };
    try {
      const result = await verify(id);
      // A stale verdict must not enable an update in another folder.
      if (before === revision && result.model_id === id) checks = { ...checks, [id]: result };
    } catch (error) {
      if (before === revision) checkErrors = { ...checkErrors, [id]: plainError(error).message };
    } finally {
      checking = '';
    }
  }
  async function fetchModel(entry: ManagedModel) {
    const model = entry.target;
    const id = model.model_id;
    if (
      busy ||
      checking ||
      busyDownload(model) ||
      isComingSoon(model) ||
      snapshot.model_directory_missing ||
      (offline && model.automated_download_allowed) ||
      (needsTerms(model) && !accepted[id]) ||
      (!model.automated_download_allowed && !('native_scale' in model))
    )
      return;
    starting = { ...starting, [id]: true };
    checks = {}; // Shared component files may change.
    checkErrors = {};
    try {
      await download(model, accepted[id] === true);
    } finally {
      starting = { ...starting, [id]: false };
    }
  }
  function termsChanged(id: string, event: Event) {
    accepted = { ...accepted, [id]: (event.currentTarget as HTMLInputElement).checked };
  }
  function downloadLabel(entry: ManagedModel): string {
    const model = entry.target;
    if (!model.automated_download_allowed)
      return $t('modelLibrary.action.chooseExternalCheckpoint');
    if (downloadErrors[model.model_id]) return $t('common.tryAgain');
    if (model.installed || checks[model.model_id]?.status === 'mismatch')
      return $t('modelManager.action.update');
    if (statusOf(entry) === 'partial') return $t('modelManager.action.resume');
    return $t('common.download');
  }
  $: licenseRights = (model: ManagedTarget): string => {
    if (
      model.license_name?.startsWith('PolyForm Shield') ||
      model.license_name?.startsWith('PolyForm-Shield')
    )
      return $t('modelLibrary.rights.polyformAllowed');
    return model.commercial_use_allowed === true
      ? model.attribution_required
        ? $t('modelLibrary.rights.allowedAttribution')
        : $t('modelLibrary.rights.allowed')
      : model.commercial_use_allowed === false
        ? $t('modelLibrary.rights.notAllowed')
        : $t('modelLibrary.rights.unresolved');
  };
</script>

<Dialog
  variant="sheet"
  backdropClass="library-backdrop"
  dialogClass="model-manager-sheet"
  titleId="models-manager-title"
  title={$t('modelLibrary.title')}
  describedBy="models-manager-description"
  showCloseButton
  onClose={close}
>
  <div class="manager-head">
    <p id="models-manager-description">{$t('modelManager.description')}</p>
    <div class="manager-filters">
      <label class="manager-search">
        <span>{$t('modelManager.search')}</span>
        <input
          data-autofocus
          type="search"
          bind:value={query}
          placeholder={$t('modelManager.searchPlaceholder')}
        />
      </label>
      <label>
        <span>{$t('modelManager.filterTask')}</span>
        <select bind:value={task}>
          <option value="all">{$t('modelManager.allTasks')}</option>
          {#each managerTasks.filter((item) => !studioFocused(settings) || ['photo', 'fix', 'video', 'auxiliary'].includes(item)) as item}<option
              value={item}
            >
              {taskLabel(item)}
            </option>{/each}
        </select>
      </label>
      <label>
        <span>{$t('modelManager.filterStatus')}</span>
        <select bind:value={filter}>
          <option value="all">{$t('modelManager.allStatuses')}</option>
          {#each managerStatuses as item}<option value={item}>{statusLabel(item)}</option>{/each}
        </select>
      </label>
    </div>
    <div class="manager-meta" role="status" aria-live="polite">
      <span>{$t('modelManager.count', { shown: visible.length, total: entries.length })}</span>
      {#if downloads.length}<span>
          {$t('modelManager.downloadCount', { count: downloads.length })}
        </span>{/if}
      {#if checking}<span>{$t('modelManager.check.running')}</span>{/if}
    </div>
  </div>
  {#if snapshot.model_directory_missing}
    <section class="manager-warning" role="alert">
      <span>
        {$t('modelLibrary.missingFolder.message', { path: settings.model_directory ?? '' })}
      </span>
      <div class="manager-actions">
        <button
          type="button"
          class="button compact"
          disabled={busy || Boolean(checking)}
          on:click={chooseModelFolder}
        >
          {$t('modelLibrary.missingFolder.chooseFolder')}
        </button>
        <button
          type="button"
          class="button compact"
          disabled={busy || Boolean(checking)}
          on:click={resetModelFolder}
        >
          {$t('settings.storage.modelFolder.reset')}
        </button>
      </div>
    </section>
  {/if}
  {#if actionError}
    <div class="manager-error">
      <InlineMessage
        raw={actionError.details || actionError.message}
        message={formatActionErrorLine(actionError)}
        context={actionError.context ?? ''}
        onDetails={onShowErrorDetails
          ? () => actionError && onShowErrorDetails?.(actionError)
          : undefined}
      />
    </div>
  {/if}
  <div class="manager-body">
    <nav class="manager-list" bind:this={listEl} aria-label={$t('modelLibrary.title')}>
      {#each visible as entry, index (entry.target.model_id)}
        {@const model = entry.target}
        {@const status = statusOf(entry)}
        <button
          type="button"
          class="manager-row"
          class:current={selectedId === model.model_id}
          aria-pressed={selectedId === model.model_id}
          tabindex={selectedId === model.model_id ? 0 : -1}
          on:keydown={(event) => void rowKey(event, index)}
          on:click={() => (selectedId = model.model_id)}
        >
          <span class="manager-row-name">{entry.name}</span>
          <span class="manager-row-desc">
            {entry.summary || entry.tasks.map((item) => taskLabel(item)).join(' · ')}
          </span>
          <small>{fmt(entry.size)}</small><span
            class="manager-status"
            class:warn={status === 'mismatch' || status === 'failed'}
            class:ok={status === 'verified'}
          >
            {rowLabel(entry)}
          </span>
        </button>
      {:else}
        <p class="manager-empty">{$t('modelManager.empty')}</p>
      {/each}
    </nav>
    <div class="manager-detail">
      {#if selected}
        {@const entry = selected}
        {@const model = entry.target}
        {@const dl = byDownload.get(model.model_id)}
        {@const status = statusOf(entry)}
        {@const result = checks[model.model_id]}
        <article class="manager-card">
          <div class="manager-detail-title">
            <h3>{entry.name}</h3>
            <span
              class="manager-status"
              class:warn={status === 'mismatch' || status === 'failed'}
              class:ok={status === 'verified'}
            >
              {statusLabel(status)}
            </span>
          </div>
          {#if entry.summary}<p class="manager-summary">{entry.summary}</p>{/if}
          {#if entry.description}<p>{entry.description}</p>{/if}
          {#if studioFocused(settings)}
            {#if model.model_id === 'seedvr2_recover_3b_q4'}
              <p class="manager-status warn">{$t('studio.focus.recoverWarning')}</p>
            {:else if model.model_id === 'windowseat_q2'}
              <p class="manager-status warn">{$t('studio.focus.reflectionWarning')}</p>
            {:else if model.model_id === 'localsr_faces_x1'}
              <p class="manager-status warn">{$t('studio.focus.faceWarning')}</p>
            {/if}
          {/if}
          <div class="manager-tags">
            {#each entry.tasks as item}<span class="pill">{taskLabel(item)}</span>{/each}
          </div>
          <dl class="manager-facts">
            <div>
              <dt>{$t('modelLibrary.kv.size')}</dt>
              <dd>{fmt(entry.size)}</dd>
            </div>
            {#if status === 'partial' || status === 'missing'}
              <div>
                <dt>{$t('modelManager.remaining')}</dt>
                <dd>{fmt(remainingBytes(entry, keptDownloadBytes[model.model_id] ?? 0))}</dd>
              </div>
            {/if}
            <div>
              <dt>{$t('benchmark.share.field.memory')}</dt>
              <dd>{managerRequirements(entry, $t, $activeLocale)}</dd>
            </div>
            <div>
              <dt>{$t('modelManager.compat.title')}</dt>
              <dd>{managerCompatibility(entry, snapshot, settings, $t)}</dd>
            </div>
            <div>
              <dt>{$t('modelLibrary.kv.license')}</dt>
              <dd>
                {#if model.license_url && !isComingSoon(model)}<button
                    class="link-button"
                    type="button"
                    on:click={() => void openLicense(model.model_id)}
                  >
                    {model.license_name || '—'} ↗
                  </button>{:else}{model.license_name || '—'}{/if}
              </dd>
            </div>
            {#if 'licenses' in model && model.licenses?.length}
              {#each model.licenses as component (component.part)}
                <div>
                  <dt>{component.part}</dt>
                  <dd>
                    {#if 'temporal_window' in model && component.url && !isComingSoon(model)}<button
                        type="button"
                        class="link-button"
                        on:click={() => void openLicense(model.model_id, component.part)}
                      >
                        {component.license_name} · {component.holder} ↗
                      </button>{:else}{component.license_name} · {component.holder}{/if}
                  </dd>
                </div>
              {/each}
            {/if}
            <div>
              <dt>{$t('modelLibrary.kv.commercialUse')}</dt>
              <dd>{licenseRights(model)}</dd>
            </div>
            {#if model.source_url && !isComingSoon(model)}<div>
                <dt>{$t('modelLibrary.kv.source')}</dt>
                <dd>
                  <button
                    type="button"
                    class="link-button"
                    on:click={() => void openSource(model.model_id)}
                  >
                    {model.author || $t('modelLibrary.kv.modelSourceLink')} ↗
                  </button>
                </dd>
              </div>{/if}
          </dl>
          <p class="manager-note">{$t('modelManager.compat.note')}</p>
          {#if result}
            <div class="manager-check" class:warn={result.status === 'mismatch'} role="status">
              <strong>
                {result.status === 'unavailable'
                  ? $t('modelManager.check.unavailable')
                  : statusLabel(result.status)}
              </strong>
              {#if result.status !== 'unavailable'}
                <span>
                  {$t('modelManager.check.files', {
                    verified: result.verified_files,
                    total: result.total_files,
                    missing: result.missing_files,
                    partial: result.partial_files,
                    mismatch: result.mismatched_files,
                  })}
                </span>
              {/if}
            </div>
          {/if}
          {#if checkErrors[model.model_id]}
            <div class="manager-check warn" role="alert">
              <strong>{$t('modelManager.check.failed')}</strong><span>
                {checkErrors[model.model_id]}
              </span>
            </div>
          {/if}
          {#if dl}
            <section
              class="manager-progress"
              aria-label={$t('modelLibrary.downloads.progressAria', { name: entry.name })}
            >
              <span>
                {dl.status === 'queued'
                  ? $t('modelLibrary.download.waiting')
                  : dl.phase === 'verifying'
                    ? $t('download.phase.verifying')
                    : dl.phase === 'preparing'
                      ? $t('modelLibrary.download.preparingMacPercent', {
                          percent: Math.round(dl.progress),
                        })
                      : $t('modelLibrary.download.downloadingPercent', {
                          percent: Math.round(dl.progress),
                        })}
              </span>
              <Progress
                value={dl.progress / 100}
                label={$t('modelLibrary.downloads.progressAria', { name: entry.name })}
              />
              <span>
                {downloadDetails[model.model_id] ||
                  progressBytes(dl.downloaded_bytes ?? 0, dl.total_bytes ?? 0)}
              </span>
            </section>
          {/if}
          {#if downloadErrors[model.model_id]}
            <p class="manager-check warn" role="alert">
              {downloadFailures[model.model_id]
                ? downloadFailureText(downloadFailures[model.model_id], false).detail
                : downloadErrors[model.model_id]}
            </p>
          {/if}
          {#if !isComingSoon(model) && !dl}
            {#if needsTerms(model)}
              <label class="manager-terms">
                <input
                  type="checkbox"
                  checked={accepted[model.model_id] === true}
                  on:change={(event) => termsChanged(model.model_id, event)}
                />
                {$t('modelManager.licenceReview')}
                {termsLabel(model)}
              </label>
            {/if}
            {#if offline && model.automated_download_allowed}<p class="manager-note">
                {$t('modelManager.offline')}
              </p>{/if}
            {#if !model.automated_download_allowed && !('native_scale' in model)}<p
                class="manager-note"
              >
                {$t('modelManager.unavailableDownload')}
              </p>{/if}
          {:else if isComingSoon(model)}
            <p class="manager-note">{$t('modelLibrary.comingSoon.tip')}</p>
          {/if}
        </article>
        <div class="manager-bottom">
          {#if dl}
            <button
              type="button"
              class="button"
              disabled={dl.phase === 'preparing'}
              aria-label={$t('modelLibrary.downloads.cancelAria', { name: entry.name })}
              on:click={() => void cancelDownload(model.model_id)}
            >
              {$t('statusBar.action.cancel')}
            </button>
          {:else}
            <button
              type="button"
              class="button"
              disabled={busy ||
                Boolean(checking) ||
                busyDownload(model) ||
                isComingSoon(model) ||
                Boolean(snapshot.model_directory_missing)}
              on:click={() => void check(entry)}
            >
              {checking === model.model_id
                ? $t('modelManager.check.running')
                : $t('modelManager.action.check')}
            </button>
            {#if !isComingSoon(model)}
              <button
                type="button"
                class="button primary"
                disabled={busy ||
                  Boolean(checking) ||
                  busyDownload(model) ||
                  Boolean(snapshot.model_directory_missing) ||
                  (offline && model.automated_download_allowed) ||
                  (!model.automated_download_allowed && !('native_scale' in model)) ||
                  (needsTerms(model) && !accepted[model.model_id])}
                on:click={() => void fetchModel(entry)}
              >
                {starting[model.model_id]
                  ? $t('modelLibrary.download.waitingEllipsis')
                  : downloadLabel(entry)}
              </button>
            {/if}
          {/if}
        </div>
      {:else}
        <p class="manager-empty">{$t('modelManager.empty')}</p>
      {/if}
    </div>
  </div>
</Dialog>

<style>
  :global(.model-manager-sheet) {
    width: min(1120px, calc(100vw - 24px));
    height: min(760px, calc(100vh - 24px));
  }
  .manager-head {
    flex: none;
    padding: var(--space-5) calc(var(--space-6) + var(--space-2));
    border-bottom: 1px solid var(--divider);
  }
  .manager-head p {
    margin: 0 0 calc(var(--space-4) + var(--space-1));
    color: var(--secondary);
    line-height: 1.4;
  }
  .manager-filters {
    display: grid;
    grid-template-columns: minmax(150px, 2fr) minmax(108px, 1fr) minmax(108px, 1fr);
    gap: var(--space-5);
  }
  .manager-filters label {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: var(--space-3);
    color: var(--secondary);
    font-size: var(--text-sm);
  }
  .manager-filters :is(input, select) {
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
    min-height: 34px;
    padding: var(--space-3) calc(var(--space-4) + var(--space-1));
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--panel);
    color: var(--text);
    font: inherit;
  }
  .manager-meta {
    display: flex;
    gap: var(--space-6);
    margin-top: calc(var(--space-4) + var(--space-1));
    color: var(--secondary);
    font-size: var(--text-sm);
    flex-wrap: wrap;
  }
  .manager-warning,
  .manager-error {
    padding: var(--space-4) calc(var(--space-6) + var(--space-2));
    border-bottom: 1px solid var(--divider);
    color: var(--warning-text);
    overflow-wrap: anywhere;
  }
  .manager-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-4);
    margin-top: var(--space-4);
  }
  .manager-body {
    flex: 1 1 0;
    min-height: 0;
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(220px, 0.9fr) minmax(300px, 1.2fr);
  }
  .manager-list {
    min-width: 0;
    overflow-y: auto;
    overflow-x: hidden;
    padding: var(--space-4);
    border-right: 1px solid var(--divider);
    background: var(--recess);
  }
  .manager-row {
    width: 100%;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--space-3) var(--space-4);
    align-items: start;
    text-align: left;
    padding: calc(var(--space-4) + var(--space-1));
    margin: var(--space-1) 0;
    border: 1px solid transparent;
    border-radius: var(--radius);
    color: var(--text);
    background: transparent;
  }
  .manager-row:hover {
    background: var(--hover);
  }
  .manager-row.current {
    border-color: var(--border);
    background: var(--panel);
  }
  .manager-row-name {
    grid-column: 1/-1;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .manager-row-desc {
    grid-column: 1/-1;
    color: var(--secondary);
    line-height: 1.3;
    overflow-wrap: anywhere;
  }
  .manager-row small {
    align-self: center;
    color: var(--secondary);
  }
  .manager-status {
    font-size: var(--text-sm);
    color: var(--secondary);
    max-width: 100%;
    overflow-wrap: anywhere;
  }
  .manager-status.ok {
    color: var(--text);
    font-weight: 600;
  }
  .manager-status.warn,
  .manager-check.warn {
    color: var(--warning-text);
  }
  .manager-detail {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .manager-card {
    padding: var(--space-6) calc(var(--space-6) + var(--space-2));
    overflow-y: auto;
    overflow-x: hidden;
    overflow-wrap: anywhere;
    flex: 1 1 auto;
    min-height: 0;
  }
  .manager-detail-title {
    display: flex;
    justify-content: space-between;
    gap: var(--space-4);
    align-items: baseline;
    flex-wrap: wrap;
  }
  .manager-detail-title h3 {
    margin: 0;
    font-size: var(--text-2xl);
  }
  .manager-card p {
    margin: calc(var(--space-4) + var(--space-1)) 0;
    line-height: 1.45;
  }
  .manager-summary,
  .manager-note {
    color: var(--secondary);
  }
  .manager-tags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    margin: var(--space-5) 0;
  }
  .manager-facts {
    margin: var(--space-5) 0;
    display: grid;
    gap: var(--space-4);
    font-size: var(--text-sm);
  }
  .manager-facts div {
    display: grid;
    grid-template-columns: minmax(92px, 0.8fr) minmax(0, 1.4fr);
    gap: var(--space-4);
    padding-bottom: var(--space-3);
    border-bottom: 1px solid var(--hairline-faint);
  }
  .manager-facts dt {
    color: var(--secondary);
  }
  .manager-facts dd {
    margin: 0;
    text-align: right;
    overflow-wrap: anywhere;
  }
  .manager-facts .link-button {
    white-space: normal;
    text-align: right;
  }
  .manager-check,
  .manager-progress {
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: calc(var(--space-4) + var(--space-1));
    margin: calc(var(--space-4) + var(--space-1)) 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    background: var(--recess);
    font-size: var(--text-sm);
  }
  .manager-terms {
    display: flex;
    align-items: flex-start;
    gap: var(--space-4);
    line-height: 1.4;
    margin-top: var(--space-5);
    font-size: var(--text-sm);
  }
  .manager-terms input {
    flex: none;
    margin-top: var(--space-1);
  }
  .manager-bottom {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-4);
    padding: var(--space-5) calc(var(--space-6) + var(--space-2));
    border-top: 1px solid var(--divider);
    background: var(--dialog-bg);
    flex: none;
  }
  .manager-empty {
    padding: var(--space-6);
    color: var(--secondary);
  }
  @media (max-width: 680px) {
    .manager-head {
      padding: var(--space-4) var(--space-5);
    }
    .manager-filters {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
      gap: var(--space-4);
    }
    .manager-search {
      grid-column: 1/-1;
    }
    .manager-body {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(100px, 0.6fr) minmax(0, 1fr);
    }
    .manager-list {
      border-right: 0;
      border-bottom: 1px solid var(--divider);
    }
    .manager-card {
      padding: var(--space-5);
    }
    .manager-bottom {
      padding: var(--space-4) var(--space-5);
    }
  }
</style>
