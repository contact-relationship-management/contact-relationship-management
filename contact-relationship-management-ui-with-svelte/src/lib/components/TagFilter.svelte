<!--
  TagFilter — narrow a list to the records that carry one tag (CRM-R47). The service leaves out
  records a masked reader may not see, so this reveals nothing the list does not.

  Props
    - value  the chosen tag name, bindable; empty means no filter
-->
<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import { listTags } from "#lib/api/crm.js";
  import { unlessRefused } from "#lib/errors.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import { t } from "#lib/i18n.svelte.js";

  let { value = $bindable("") }: { value?: string } = $props();

  const tags = resource(() => unlessRefused(listTags()));
  const all = $derived(tags.value ?? []);
</script>

<LoadError error={tags.error} label={t("tag.filter")} testid="tag-filter-error" />
{#if all.length > 0}
  <label>
    {t("tag.filter")}
    <select bind:value data-testid="tag-filter">
      <option value="">{t("tag.any")}</option>
      {#each all as tag (tag.pid)}<option value={tag.name}>{tag.name}</option>{/each}
    </select>
  </label>
{/if}
