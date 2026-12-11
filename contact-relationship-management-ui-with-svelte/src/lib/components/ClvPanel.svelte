<!--
  An account's customer lifetime value (CRM-R13, CRM-R60): what has been won per currency, the
  margin on it, and a discounted look-ahead from a retention the reader supplies. Every figure
  comes from the service; amounts of different currencies are never added.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import { accountClv, type Clv } from "#lib/api/crm.js";
  import { money } from "#lib/money.js";
  import { errorMessage } from "#lib/errors.js";
  import { i18n, t, tf } from "#lib/i18n.svelte.js";
  import { formatBasisPoints, formatDateTime, parseNumber, parseScaled } from "#lib/locale-format.js";

  let { pid }: { pid: string } = $props();

  let margin = $state("");
  let retention = $state("");
  let years = $state("3");
  let discount = $state("");
  let fromHistory = $state(false);
  let convertTo = $state("");
  let closeDay = $state(false);
  let result = $state<Clv | null>(null);
  let error = $state<string | null>(null);

  // Each deal at its own closing day's rate is for the total alone: not with a margin or look-ahead.
  const closeDayAllowed = $derived(
    closeDay && !!convertTo.trim() && !margin.trim() && !retention.trim() && !fromHistory,
  );

  /** A percentage typed in the page's format (`12.5`, or `12,5` in German) is 1250 basis points. */
  const bps = (percent: string) => parseScaled(percent, 2);

  let requestSeq = 0;

  async function run(targetPid: string = pid) {
    const seq = ++requestSeq;
    error = null;
    const typed = [margin, retention, discount].filter((x) => x.trim()).map(bps);
    const typedYears = years.trim() ? parseNumber(years) : 0;
    if (typed.includes(null) || typedYears === null) {
      error = t("number.invalid");
      return;
    }
    try {
      const next = await accountClv(targetPid, {
        marginBps: margin.trim() ? (bps(margin) ?? undefined) : undefined,
        retentionBps: !fromHistory && retention.trim() ? (bps(retention) ?? undefined) : undefined,
        retentionFromHistory: fromHistory,
        convertTo: convertTo.trim().toUpperCase() || undefined,
        rateBasis: closeDayAllowed ? "close_day" : undefined,
        years: fromHistory || retention.trim() ? typedYears : undefined,
        discountBps: discount.trim() ? (bps(discount) ?? undefined) : undefined,
      });
      if (seq === requestSeq) result = next;
    } catch (cause) {
      if (seq === requestSeq) error = errorMessage(cause);
    }
  }
  $effect(() => {
    const currentPid = pid;
    untrack(() => {
      void run(currentPid);
    });
  });
</script>

{#snippet lines(label: string, amounts: Record<string, number>, testid: string)}
  <p>
    {label}:
    {#each Object.entries(amounts) as [currency, minor] (currency)}
      <span class="chip" data-testid={testid}>{money(minor, currency, i18n.locale)}</span>
    {/each}
  </p>
{/snippet}

<section class="panel" data-testid="clv-panel">
  <h2>{t("clv.title")}</h2>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void run();
    }}
  >
    <label>{t("clv.margin")} <input bind:value={margin} inputmode="decimal" size="5" data-testid="clv-margin" /></label>
    <label>{t("clv.retention")} <input bind:value={retention} inputmode="decimal" size="5" data-testid="clv-retention" /></label>
    <label>{t("rpt.convertTo")} <input bind:value={convertTo} maxlength="3" size="4" data-testid="clv-convert" /></label>
    <label>
      <input
        type="checkbox"
        bind:checked={closeDay}
        disabled={!convertTo.trim() || !!margin.trim() || !!retention.trim() || fromHistory}
        data-testid="clv-close-day"
      />
      {t("clv.closeDay")}
    </label>
    <label>
      <input type="checkbox" bind:checked={fromHistory} data-testid="clv-history" />
      {t("clv.fromHistory")}
    </label>
    <label>{t("clv.years")} <input bind:value={years} inputmode="numeric" size="3" data-testid="clv-years" /></label>
    <label>{t("clv.discount")} <input bind:value={discount} inputmode="decimal" size="5" data-testid="clv-discount" /></label>
    <button type="submit" data-testid="clv-run">{t("clv.run")}</button>
  </form>
  {#if error}
    <p class="error" data-testid="clv-error">{error}</p>
  {:else if result}
    {#if result.clv_minor === null}
      <p class="muted" data-testid="clv-masked">{t("clv.masked")}</p>
    {:else}
      {@render lines(t("clv.won"), result.clv_minor, "clv-won")}
      {#if result.margin_minor}{@render lines(t("clv.marginResult"), result.margin_minor, "clv-margin-result")}{/if}
      {#if result.projection}
        {#if result.projection.retention_history_bps}
          <p data-testid="clv-history-retention">
            {t("clv.historyRetention")}:
            {#each Object.entries(result.projection.retention_history_bps) as [currency, bps] (currency)}
              <span class="chip">{currency} {formatBasisPoints(bps)}</span>
            {/each}
          </p>
        {/if}
        {@render lines(t("clv.base"), result.projection.annual_base_minor, "clv-base")}
        {@render lines(t("clv.projected"), result.projection.projected_minor, "clv-projected")}
        {@render lines(t("clv.total"), result.projection.total_minor, "clv-total")}
      {/if}
    {/if}
    {#if result.convert_to}
      <p data-testid="clv-converted">
        {t("clv.inOne")} ({result.convert_to}):
        {t("clv.won")} {money(result.converted_minor, result.convert_to, i18n.locale)}
        {#if result.margin_converted_minor != null}
          · {t("clv.marginResult")} {money(result.margin_converted_minor, result.convert_to, i18n.locale)}
        {/if}
        {#if result.projection?.converted}
          · {t("clv.projected")} {money(result.projection.converted.projected_minor, result.convert_to, i18n.locale)}
          · {t("clv.total")} {money(result.projection.converted.total_minor, result.convert_to, i18n.locale)}
        {/if}
      </p>
      {#if result.unconverted?.length}
        <p class="muted small" data-testid="clv-unconverted">
          {t("rpt.unconverted")}: {result.unconverted.map((u) => u.currency).join(", ")}
        </p>
      {/if}
    {/if}
    {#if result.rate_day_zone}
      <p class="muted small" data-testid="clv-zone">
        {tf("days.countedIn", { zone: result.rate_day_zone })}
      </p>
    {/if}
    <p class="muted small">{formatDateTime(result.as_of)}</p>
  {/if}
</section>
