<script lang="ts">
  import SearchView from "#lib/SearchView.svelte";
  import type { PageProps } from "./$types";

  let { data }: PageProps = $props();
</script>

<SearchView locale={data.locale} />
