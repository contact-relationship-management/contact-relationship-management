<script lang="ts">
  import Landing from "#lib/Landing.svelte";
  import type { PageProps } from "./$types";

  let { data }: PageProps = $props();
</script>

<svelte:head>
  <title>Contact Relationship Management</title>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -->
  {@html data.jsonLd}
</svelte:head>

<Landing hero={data.hero} body={data.body} />
