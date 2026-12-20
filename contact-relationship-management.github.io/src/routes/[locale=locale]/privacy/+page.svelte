<script lang="ts">
  import Doc from "#lib/Doc.svelte";
  import type { PageProps } from "./$types";

  let { data }: PageProps = $props();
</script>

<svelte:head>
  <title>{data.title} · Contact Relationship Management</title>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -->
  {@html data.jsonLd}
</svelte:head>

<Doc html={data.html} path={data.path} locale={data.locale} />
