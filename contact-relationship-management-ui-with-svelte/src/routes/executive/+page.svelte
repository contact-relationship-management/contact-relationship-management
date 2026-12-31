<!--
  Sales executive area (`/executive`): the period pack (deals won /
  lost with per-currency won value, lost reasons verbatim, leads,
  tickets, activities, consent withdrawals), stale-deal aging,
  pipeline-hygiene findings, and the stored forecast-trend series.
  All numbers server-derived; currencies never merged.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import { errorMessage, hidesDeals, section, type Section } from "#lib/errors.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import LoadError from "#lib/components/LoadError.svelte";
  import {
    executivePack,
    forecastTrends,
    leadershipOutcomes,
    pipelineHygiene,
    slaAttainment,
    staleDeals,
    type LeadershipOutcomes,
  } from "#lib/api/crm.js";
  import { money } from "#lib/money.js";
  import { i18n, t, tf } from "#lib/i18n.svelte.js";
  import { formatDateRange, formatDateTime, formatPercent } from "#lib/locale-format.js";

  type Pack = Awaited<ReturnType<typeof executivePack>>;
  type Trends = Awaited<ReturnType<typeof forecastTrends>>;
  type Attainment = Awaited<ReturnType<typeof slaAttainment>>;
  type Aging = Awaited<ReturnType<typeof staleDeals>>;
  type Hygiene = Awaited<ReturnType<typeof pipelineHygiene>>;

  // Each section is loaded on its own, and says for itself when its load failed (CRM-T546):
  // a failure in one never reads as "none" there, nor empties the others.
  let pack = $state<Section<Pack> | null>(null);
  let stale = $state<Section<Aging> | null>(null);
  let hygiene = $state<Section<Hygiene> | null>(null);
  // The service refuses the stored forecasts to a reader who may not open every deal (CRM-T446).
  let trends = $state<Section<Trends> | null>(null);
  let attainment = $state<Section<Attainment> | null>(null);
  let outcomes = $state<Section<LeadershipOutcomes> | null>(null);
  // The window both period views are asked for; empty ends are the service's default (30 days to now).
  let from = $state("");
  let to = $state("");

  // Only the newest answer for the period views is shown.
  let windowSeq = 0;

  function loadWindow(window?: { from: string; to: string }) {
    const seq = ++windowSeq;
    const current = () => seq === windowSeq;
    void section(executivePack(window)).then((next) => {
      if (current()) pack = next;
    });
    void section(slaAttainment(window)).then((next) => {
      if (current()) attainment = next;
    });
    void section(leadershipOutcomes(window)).then((next) => {
      if (current()) outcomes = next;
    });
  }

  $effect(() => {
    untrack(() => loadWindow());
    void section(staleDeals()).then((next) => (stale = next));
    void section(pipelineHygiene()).then((next) => (hygiene = next));
    // A refusal here is the rule about who may see deal totals, said in its own words below.
    void forecastTrends().then(
      (value) => (trends = { value, error: null, refused: false }),
      (cause) =>
        (trends = hidesDeals(cause)
          ? { value: null, error: null, refused: true }
          : { value: null, error: errorMessage(cause), refused: false }),
    );
    return () => {
      windowSeq += 1;
    };
  });

  const staleDealsShown = $derived(
    (stale?.value?.deals ?? []).filter((deal) => deal.stale),
  );

  const staleColumns = $derived([
    { id: "deal", header: t("col.deal") },
    { id: "stage", header: t("deal.stage") },
    { id: "days", kind: "number", total: "avg", header: t("col.daysInStage") },
    { id: "amount", kind: "money", header: t("common.amount"), accessor: (r: Record<string, unknown>) => r.amount_minor, format: (_v: unknown, r: Record<string, unknown>) => String(r.amount) },
  ]);
  const staleRows = $derived(
    staleDealsShown.map((d) => ({
      id: d.pid,
      deal: d.name,
      stage: d.stage ?? "—",
      days: d.days_in_stage,
      amount_minor: d.amount_minor,
      amount: money(d.amount_minor, d.currency, i18n.locale),
    })),
  );
  const hygieneColumns = $derived([
    { id: "rule", header: t("col.rule") },
    { id: "detail", header: t("col.detail") },
  ]);
  const hygieneRows = $derived(
    (hygiene?.value?.findings ?? []).map((f, index) => ({ id: String(index), rule: f.rule, detail: f.detail })),
  );
  const attainmentColumns = $derived([
    { id: "ticket", header: t("col.ticket") },
    { id: "measure", header: t("col.measure") },
    { id: "due", kind: "timestamp", header: t("col.dueAt") },
    { id: "outcome", kind: "chip", header: t("col.outcome") },
  ]);
  const attainmentRows = $derived(
    (attainment?.value?.deadlines ?? []).map((d) => ({
      id: `${d.pid}-${d.measure}`,
      ticket: d.title,
      measure: t(d.measure === "first_response" ? "exec.measure.firstResponse" : "exec.measure.resolution"),
      due: d.due_at,
      outcome: t(
        d.outcome === "met"
          ? "exec.outcome.met"
          : d.outcome === "missed"
            ? "exec.outcome.missed"
            : "exec.outcome.undecided",
      ),
    })),
  );
  const trendColumns = $derived([
    { id: "taken", kind: "date", header: t("col.taken") },
    { id: "totals", header: t("col.totals") },
  ]);
  const trendRows = $derived(
    (trends?.value?.series ?? []).map((snap) => ({
      id: snap.taken_on,
      taken: snap.taken_on,
      totals:
        snap.totals === null
          ? "—"
          : Object.entries(snap.totals)
              .map(([currency, minor]) => money(minor, currency, i18n.locale))
              .join(" "),
    })),
  );
  const outcomeTicketColumns = $derived([
    { id: "title", header: t("col.ticket") },
    { id: "status", kind: "chip", header: t("common.status") },
    { id: "metric", kind: "number", header: t("exec.ageDays") },
  ]);
  const breachedOutcomeRows = $derived(
    (outcomes?.value?.breached ?? []).map((b) => ({
      id: b.pid,
      title: b.title,
      status: b.status,
      metric: b.overdue_hours,
    })),
  );
  const reopenedOutcomeRows = $derived(
    (outcomes?.value?.reopened ?? []).map((r) => ({
      id: r.pid,
      title: r.title,
      status: r.status,
      metric: r.reopen_count,
    })),
  );
  const stuckOutcomeRows = $derived(
    (outcomes?.value?.stuck ?? []).map((s) => ({
      id: s.pid,
      title: s.title,
      status: s.status,
      metric: s.idle_days,
    })),
  );
  const oldestOpenRows = $derived(
    (outcomes?.value?.oldest_open ?? []).map((o) => ({
      id: o.pid,
      title: o.title,
      status: o.status,
      metric: o.age_days,
    })),
  );
  const returningThemeColumns = $derived([
    { id: "label", header: t("common.name") },
    { id: "count", kind: "number", header: t("rpt.measure.count") },
    { id: "closed_with_action", kind: "number", header: t("ticket.themeAction") },
  ]);
  const returningThemeRows = $derived(
    (outcomes?.value?.themes_returned.themes ?? []).map((th) => ({
      id: th.key,
      label: th.label,
      count: th.count,
      closed_with_action: th.closed_with_action,
    })),
  );
</script>

<svelte:head><title>{t("nav.executive")} — CRM</title></svelte:head>

<h1>{t("nav.executive")}</h1>

<form
  class="panel"
  onsubmit={(event) => {
    event.preventDefault();
    loadWindow({ from, to });
  }}
  data-testid="exec-window-form"
>
  <label>{t("rpt.from")} <input type="date" bind:value={from} data-testid="exec-from" /></label>
  <label>{t("rpt.to")} <input type="date" bind:value={to} data-testid="exec-to" /></label>
  <button type="submit" data-testid="exec-show">{t("attr.run")}</button>
</form>

{#if outcomes?.error}
  <h2>{t("exec.outcomes")}</h2>
  <LoadError error={outcomes.error} testid="exec-outcomes-error" />
{:else if outcomes?.value}
  {const shown = $derived(outcomes.value)}
  <h2>{t("exec.outcomes")}</h2>
  <p class="muted" data-testid="exec-outcomes-note">
    {shown.derivation}
    {#if shown.as_of}· {t("rpt.asOf")}: {formatDateTime(shown.as_of)}{/if}
  </p>
  <section class="tiles" data-testid="exec-outcomes-tiles">
    <div class="tile"><strong>{shown.breached_count}</strong><span>{t("ticket.breached")}</span></div>
    <div class="tile"><strong>{shown.reopened_count}</strong><span>{t("exec.reopened")}</span></div>
    <div class="tile"><strong>{shown.stuck_count}</strong><span>{t("ticket.stuck")}</span></div>
    <div class="tile"><strong>{shown.oldest_open_count}</strong><span>{t("exec.oldestOpen")}</span></div>
    <div class="tile"><strong>{shown.themes_returned.themes.length}</strong><span>{t("exec.themesReturned")}</span></div>
  </section>
  {#if breachedOutcomeRows.length > 0}
    <h3>{t("ticket.breached")}</h3>
    <DataTable label={t("ticket.breached")} columns={outcomeTicketColumns} rows={breachedOutcomeRows} testid="exec-outcomes-breached" />
  {/if}
  {#if reopenedOutcomeRows.length > 0}
    <h3>{t("exec.reopened")}</h3>
    <DataTable label={t("exec.reopened")} columns={outcomeTicketColumns} rows={reopenedOutcomeRows} testid="exec-outcomes-reopened" />
  {/if}
  {#if stuckOutcomeRows.length > 0}
    <h3>{t("ticket.stuck")}</h3>
    <DataTable label={t("ticket.stuck")} columns={outcomeTicketColumns} rows={stuckOutcomeRows} testid="exec-outcomes-stuck" />
  {/if}
  {#if oldestOpenRows.length > 0}
    <h3>{t("exec.oldestOpen")}</h3>
    <DataTable label={t("exec.oldestOpen")} columns={outcomeTicketColumns} rows={oldestOpenRows} testid="exec-outcomes-oldest" />
  {/if}
  {#if returningThemeRows.length > 0 || shown.themes_returned.suppressed > 0}
    <h3>{t("exec.themesReturned")}</h3>
    {#if shown.themes_returned.suppressed > 0}
      <p class="muted small">{t("ticket.themeSuppressed")}: {shown.themes_returned.suppressed}</p>
    {/if}
    <DataTable label={t("exec.themesReturned")} columns={returningThemeColumns} rows={returningThemeRows} testid="exec-outcomes-themes" />
  {/if}
{/if}

<!-- The period pack is the page's main load: a window the service refuses is said here. -->
<LoadError error={pack?.error} testid="error" />
{#if pack?.value}
  {const shown = $derived(pack.value)}
  <p class="muted" data-testid="exec-window">
    {tf("exec.window", { range: formatDateRange(shown.window.from, shown.window.to) })} · {shown.note}
    {#if shown.as_of}· {t("rpt.asOf")}: {formatDateTime(shown.as_of)}{/if}
  </p>
  <section class="tiles" data-testid="exec-tiles">
    <div class="tile"><strong>{shown.deals_won}</strong><span>{t("exec.won")}</span></div>
    <div class="tile"><strong>{shown.deals_lost}</strong><span>{t("exec.lost")}</span></div>
    <div class="tile"><strong>{shown.new_leads}</strong><span>{t("exec.newLeads")}</span></div>
    <div class="tile"><strong>{shown.tickets_opened}</strong><span>{t("exec.ticketsOpened")}</span></div>
    <div class="tile"><strong>{shown.tickets_resolved}</strong><span>{t("exec.resolved")}</span></div>
    <div class="tile"><strong>{shown.consent_withdrawals}</strong><span>{t("exec.consentWithdrawals")}</span></div>
  </section>
  <p data-testid="exec-won-value">
    {t("exec.wonValue")}
    {#if shown.won_value_by_currency_minor === null}
      <span class="muted">—</span>
    {:else}
      {#each Object.entries(shown.won_value_by_currency_minor) as [currency, minor] (currency)}
        <strong>{money(minor, currency, i18n.locale)}</strong>&nbsp;<wbr />
      {:else}
        <span class="muted">{t("exec.noneInWindow")}</span>
      {/each}
    {/if}
  </p>
  {#if Object.keys(shown.lost_reasons).length > 0}
    <p data-testid="exec-lost-reasons">
      {t("exec.lostReasons")}
      {#each Object.entries(shown.lost_reasons) as [reason, count] (reason)}
        {reason} ({count})&nbsp;
      {/each}
    </p>
  {/if}
{/if}

{#if attainment?.error}
  <h2>{t("exec.attainment")}</h2>
  <LoadError error={attainment.error} testid="exec-attainment-error" />
{:else if attainment?.value}
  {const shown = $derived(attainment.value)}
  <h2>{t("exec.attainment")}</h2>
  <p class="muted">
    {shown.derivation}
    {#if shown.as_of}· {t("rpt.asOf")}: {formatDateTime(shown.as_of)}{/if}
  </p>
  <section class="tiles" data-testid="exec-attainment">
    {#each [["exec.firstResponseMet", shown.first_response], ["exec.resolutionMet", shown.resolution]] as const as [label, m] (label)}
      <div class="tile">
        <strong>{m.attained.value === null ? t("exec.noneDecided") : formatPercent(m.attained.value)}</strong>
        <span>{t(label)}</span>
        <span class="muted small">
          {tf("exec.attainedOf", { met: m.met, decided: m.attained.denominator, undecided: m.undecided })}
        </span>
      </div>
    {/each}
  </section>
  <DataTable
    label={t("exec.attainment")}
    columns={attainmentColumns}
    rows={attainmentRows}
    testid="exec-deadlines"
    empty={t("exec.noDeadlines")}
  />
{/if}

{#if stale?.error}
  <h2>{t("exec.stale")}</h2>
  <LoadError error={stale.error} testid="exec-stale-error" />
{:else if stale?.value && staleDealsShown.length > 0}
  <h2>{t("exec.stale")}</h2>
  <p class="muted">{stale.value.derivation}</p>
  <DataTable label={t("exec.stale")} columns={staleColumns} rows={staleRows} testid="exec-stale" />
{/if}

<h2>{t("exec.hygiene")}</h2>
{#if hygiene === null}
  <p>{t("common.loading")}</p>
{:else if hygiene.error}
  <LoadError error={hygiene.error} testid="exec-hygiene-error" />
{:else if hygiene.refused}
  <p class="muted">{t("common.masked")}</p>
{:else}
  <DataTable
    label={t("exec.hygiene")}
    columns={hygieneColumns}
    rows={hygieneRows}
    testid="exec-hygiene"
    empty={t("exec.noFindings")}
  />
{/if}

{#if trends?.value}
  {const shown = $derived(trends.value)}
  <h2>{t("exec.trend")}</h2>
  <p class="muted">
    {shown.note}
    {#if shown.as_of}· {t("rpt.asOf")}: {formatDateTime(shown.as_of)}{/if}
  </p>
  <DataTable
    label={t("exec.trend")}
    columns={trendColumns}
    rows={trendRows}
    testid="exec-trends"
    empty={t("exec.noSnapshots")}
  />
{:else if trends?.refused}
  <h2>{t("exec.trend")}</h2>
  <p data-testid="exec-trends-refused">{t("exec.trendHidden")}</p>
{:else if trends?.error}
  <h2>{t("exec.trend")}</h2>
  <LoadError error={trends.error} testid="exec-trends-error" />
{/if}
