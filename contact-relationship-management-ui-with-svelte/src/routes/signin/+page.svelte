<script lang="ts">
  import type { ActionData, PageData } from "./$types";
  import { enhance } from "$app/forms";
  import { fromAction } from "svelte/attachments";
  import {
    PUBLIC_FEDERATION_ONLY,
    PUBLIC_OIDC_SIGNIN_ENABLED,
  } from "$app/env/public";
  import { t } from "#lib/i18n.svelte.js";

  let { form, data }: { form: ActionData; data: PageData } = $props();
  // Opt-in SSO (EV-2): a browser navigation, not a form action.
  const ssoEnabled = PUBLIC_OIDC_SIGNIN_ENABLED === "true";
  // Federation-only mode (CRM-R100, CRM-T277): hides magic-link login completely.
  const federationOnly = PUBLIC_FEDERATION_ONLY === "true";
</script>

<!--
  Sign-in page (BFF, per-app magic-link login, PF-T18). Posts to the
  `default` server action, which calls the authentication service
  server-side with a return URL pointing back at THIS app's /verify.
  No token is held in the browser.
-->
<svelte:head><title>Sign in — Contact Relationship Management</title></svelte:head>

<h1>Sign in</h1>

{#if form?.sent}
  <div class="panel">
    <p>Check your email for a sign-in link.</p>
  </div>
{:else}
  <div class="panel">
    {#if !federationOnly}
      <form class="row" method="POST" {@attach fromAction(enhance)}>
        <label>
          Email
          <input type="email" name="email" required autocomplete="email" />
        </label>
        <button class="primary" type="submit">Send magic link</button>
      </form>
    {/if}
    {#if ssoEnabled}
      <p><a class="btn" href="/signin/sso">{t("signin.sso")}</a></p>
    {:else if federationOnly}
      <p class="error" role="alert">
        Federated sign-in is required, but SSO is not configured for this deployment.
      </p>
    {/if}
    {#if data.demoTour && !federationOnly}
      <p class="muted" data-testid="demo-hint">
        {t("signin.demo")} <code>{data.demoTour}</code>
      </p>
    {/if}
    {#if form?.error}
      <p class="error" role="alert">
        Could not send the sign-in link. Please try again.
      </p>
    {/if}
  </div>
{/if}
