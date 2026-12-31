<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import {
    followups,
    forecast,
    salesDashboard,
    slaDashboard,
  } from "#lib/api/crm.js";
  import { money } from "#lib/money.js";
  import { ratioLabel } from "#lib/format.js";
  import { i18n, t } from "#lib/i18n.svelte.js";
  import { formatDateTime } from "#lib/locale-format.js";

  const data = resource(async () => {
    const [sales, sla, forecastData, followupData] = await Promise.all([
      salesDashboard(),
      slaDashboard(),
      forecast(),
      followups(),
    ]);
    return {
      sales,
      sla,
      // `null` is a reader who may not see amounts, which is not "no forecast".
      totals: forecastData.totals_minor,
      overdue: followupData.overdue.length,
      asOf: forecastData.as_of ?? followupData.as_of ?? null,
    };
  });
  const sales = $derived(data.value?.sales ?? null);
  const sla = $derived(data.value?.sla ?? null);
  const totals = $derived<Record<string, number> | null>(data.value ? data.value.totals : {});
  const overdue = $derived(data.value?.overdue ?? 0);
  const asOf = $derived(data.value?.asOf ?? null);
  const error = $derived(data.error);

  // Tickets past a first-response or resolution deadline, across priorities.
  const breached = $derived(
    sla === null ? 0 : sla.by_priority.reduce((n, p) => n + p.breached, 0),
  );

  const winRateLabel = $derived(
    sales === null
      ? ""
      : ratioLabel(sales.win_rate, t("dash.noData")),
  );
</script>

<h1>{t("dash.title")}</h1>

{#if error}
  <p class="error" data-testid="error">{t("common.error")}: {error}</p>
{:else if sales === null || sla === null}
  <p>{t("common.loading")}</p>
{:else}
  <div class="tiles">
    <div class="tile" data-testid="tile-winrate">
      <strong>{winRateLabel}</strong>
      <span>{t("dash.winRate")}</span>
    </div>
    <a class="tile" href="/deals" data-testid="tile-deals">
      <strong>{sales.open_deals}</strong>
      <span>{t("dash.openDeals")}</span>
    </a>
    <a class="tile" href="/tickets" data-testid="tile-tickets">
      <strong>{sla.open_tickets}</strong>
      <span>{t("dash.openTickets")}</span>
    </a>
    <a class="tile" href="/tickets" data-testid="tile-breached">
      <strong>{breached}</strong>
      <span>{t("dash.breached")}</span>
    </a>
    <a class="tile" href="/followups" data-testid="tile-overdue">
      <strong>{overdue}</strong>
      <span>{t("dash.overdue")}</span>
    </a>
    <div class="tile" data-testid="tile-forecast">
      <strong>
        {#if totals === null}
          <div>{t("common.masked")}</div>
        {:else}
          {#each Object.entries(totals) as [currency, minor] (currency)}
            <div>{money(minor, currency, i18n.locale)}</div>
          {:else}
            <div>{t("dash.noData")}</div>
          {/each}
        {/if}
      </strong>
      <span>{t("dash.forecast")}</span>
    </div>
  </div>
  {#if asOf}
    <p class="muted small">{t("rpt.asOf")}: {formatDateTime(asOf)}</p>
  {/if}
{/if}

<style>
  .tiles {
    box-sizing: border-box;
    width: 100%;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
    gap: 1rem;
  }
  .tile {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    color: inherit;
  }
  .tile strong {
    font-size: 1.5rem;
  }
</style>
