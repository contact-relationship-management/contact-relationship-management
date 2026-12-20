<script lang="ts">
  import type { PageProps } from "./$types";

  let { data }: PageProps = $props();
</script>

<svelte:head>
  <title>{data.title} - CRM</title>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -->
  {@html data.jsonLd}
</svelte:head>

{@html data.hero}

{@html data.body}
