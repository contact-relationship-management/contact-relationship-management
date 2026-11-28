<script lang="ts">
  import { page } from "$app/state";
  import type { LayoutProps } from "./$types";

  let { children }: LayoutProps = $props();
</script>

<!-- Edits, confirmations and child panels belong to one contact. -->
{#key page.params.pid}
  {@render children()}
{/key}
