<!--
  Verify page (BFF, PF-T18). Opening the emailed link only shows this
  page; the Sign in button posts the token to the server action, which
  exchanges it, sets the httpOnly session cookie and redirects home
  (CRM-T424). The button stays after a failure to reach the sign-in
  service, since the link is not used up.
-->
<script lang="ts">
  import type { ActionData, PageData } from "./$types";
  import { enhance } from "$app/forms";
  import { fromAction } from "svelte/attachments";
  import { t } from "#lib/i18n.svelte.js";

  let { data, form }: { data: PageData; form: ActionData } = $props();

  const error = $derived(form?.error ?? data.error);
  const message = $derived(
    error === "missingToken"
      ? "This sign-in link is missing its token."
      : error === "serviceUnavailable"
        ? "We could not reach the sign-in service. Please try again in a moment."
        : "This sign-in link is invalid or has expired.",
  );
</script>

<svelte:head><title>Sign-in link — Contact Relationship Management</title></svelte:head>

<h1>Sign-in link</h1>
<div class="panel">
  {#if error}
    <p class="error" role="alert">{message}</p>
  {/if}
  {#if data.token && (!error || error === "serviceUnavailable")}
    <form method="POST" action="/verify" {@attach fromAction(enhance)} data-testid="verify-form">
      <input type="hidden" name="token" value={data.token} />
      <button class="primary" type="submit">{t("auth.signin")}</button>
    </form>
  {:else}
    <p><a href="/signin">Request a new link</a></p>
  {/if}
</div>
