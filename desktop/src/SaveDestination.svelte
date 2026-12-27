<script lang="ts">
  import NameField from './NameField.svelte';
  import SaveToField from './SaveToField.svelte';
  import { t } from './lib/i18n';
  import type { UiSettings } from './lib/types';

  export let outputDirectory: string;
  export let chooseOutput: () => Promise<void>;
  export let disabled = false;
  export let settings: UiSettings;
  export let updateSettings: (patch: Partial<UiSettings>) => void;
  export let mediaId: string | null = null;
</script>

<div class="destination">
  {#if typeof settings.studio_save_directory === 'string'}
    <p class="settings-note">{$t('studio.export.destinationNotice')}</p>
  {:else}
    <SaveToField {outputDirectory} {chooseOutput} {disabled} {settings} {updateSettings} />
  {/if}
  <NameField {settings} {updateSettings} {mediaId} {disabled} />
</div>
