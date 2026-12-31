<!--
  LoadError — a load that failed, said where its content would have been (CRM-T546). Nothing is
  rendered when there is no failure.

  Props
    - error   the message from `errorMessage`, or none
    - label   what failed to load, where no heading above says it
    - testid  for tests
-->
<script lang="ts">
  import { t } from "#lib/i18n.svelte.js";

  let {
    error,
    label = null,
    testid = "load-error",
  }: { error: string | null | undefined; label?: string | null; testid?: string } = $props();
</script>

{#if error}
  <p class="error" role="alert" data-testid={testid}>{label ? `${label} — ` : ""}{t("common.error")}: {error}</p>
{/if}
