<script lang="ts">
  import { t, formatNumber } from './lib/i18n';
  import { controls, neutral, type Adjustments } from './lib/photoAdjustments';
  export let path: string;
  export let onChange: (value: Adjustments | undefined) => void;
  export let onSave: (value: Adjustments) => Promise<{ name: string } | null>;
  const labels = {
    exposure: 'adjust.exposure',
    brightness: 'adjust.brightness',
    highlights: 'adjust.highlights',
    shadows: 'adjust.shadows',
    contrast: 'adjust.contrast',
    warmth: 'adjust.warmth',
    saturation: 'adjust.saturation',
  } as const;
  export let initial: Adjustments | undefined;
  export let disabled = false;
  export let canSave = false;
  let value = { ...(initial ?? neutral) };
  let saving = false;
  let saved = '';
  let error = false;
  $: changed = controls.some((key) => value[key] !== 0);
  $: onChange(changed ? { ...value } : undefined);
  $: if (value) {
    saved = '';
    error = false;
  }
  async function save() {
    saving = true;
    try {
      saved = (await onSave(value))?.name ?? '';
    } catch {
      error = true;
    } finally {
      saving = false;
    }
  }
</script>

<div class="correction">
  <strong title={path}>{path.split(/[\\/]/).pop()}</strong>
  {#each controls as key}
    {@const limit = key === 'exposure' ? 200 : 100}
    <label>
      <span>{$t(labels[key])}</span>
      <output>
        {value[key] > 0 ? '+' : ''}{key === 'exposure'
          ? formatNumber(value[key] / 100, { minimumFractionDigits: 2 })
          : value[key]}
      </output>
      <input
        aria-label={$t(labels[key])}
        type="range"
        min={-limit}
        max={limit}
        step={key === 'exposure' ? 5 : 1}
        bind:value={value[key]}
        disabled={saving || disabled}
        on:dblclick={() => (value[key] = 0)}
      />
    </label>
  {/each}
  <div class="actions">
    <button class="button" disabled={!changed || saving || disabled} on:click={() => (value = { ...neutral })}>
      {$t('enhance.panel.preset.reset')}
    </button>
    {#if canSave}
    <button class="button primary" disabled={!changed || saving || disabled} on:click={save}>
      {saving ? $t('common.savingEllipsis') : $t('adjust.save')}
    </button>
    {/if}
  </div>
  {#if changed}<p>{$t('adjust.applyOnStart')}</p>{/if}
  {#if error}<p role="alert">{$t('adjust.failed')}</p>{:else if saved}<p role="status">
      {$t('adjust.saved', { name: saved })}
    </p>{/if}
</div>

<style>
  .correction {
    padding: calc(var(--space-6) + var(--space-1));
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: calc(var(--space-6) + var(--space-1));
  }
  strong,
  output {
    font-size: var(--text-md);
    font-weight: 500;
  }
  strong {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    flex: none;
  }
  label {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: var(--space-3);
    color: var(--secondary);
    font-size: var(--text-md);
  }
  output {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  input {
    grid-column: 1 / -1;
    width: 100%;
    margin: 0;
    accent-color: var(--accent);
    cursor: ew-resize;
  }
  .actions {
    display: grid;
    gap: var(--space-4);
    grid-template-columns: auto 1fr;
  }
  .button {
    min-height: 34px;
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
