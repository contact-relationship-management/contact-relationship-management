<!--
  Sales executive area (`/executive`): the period pack (deals won /
  lost with per-currency won value, lost reasons verbatim, leads,
  tickets, activities, consent withdrawals), stale-deal aging,
  pipeline-hygiene findings, and the stored forecast-trend series.
  All numbers server-derived; currencies never merged.
-->
<script lang="ts">
  import { errorMessage, hidesDeals } from "#lib/errors.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import {
    executivePack,
    forecastTrends,
    leadershipOutcomes,
    pipelineHygiene,
    slaAttainment,
    staleDeals,
    type Finding,
    type LeadershipOutcomes,
    type StaleDeal,
  } from "#lib/api/crm.js";
  import { money } from "#lib/money.js";
  import { i18n, t, tf } from "#lib/i18n.svelte.js";
  import { formatDateRange, formatDateTime, formatPercent } from "#lib/locale-format.js";

  type Pack = Awaited<ReturnType<typeof executivePack>>;
  type Trends = Awaited<ReturnType<typeof forecastTrends>>;
  type Attainment = Awaited<ReturnType<typeof slaAttainment>>;

  let pack = $state<Pack | null>(null);
  let stale = $state<StaleDeal[]>([]);
  let staleDerivation = $state("");
  let findings = $state<Finding[]>([]);
  let trends = $state<Trends | null>(null);
  // The service refuses the stored forecasts to a reader who may not open every deal (CRM-T446).
  let trendsRefused = $state(false);
  let attainment = $state<Attainment | null>(null);
  let outcomes = $state<LeadershipOutcomes | null>(null);
  // The window both period views are asked for; empty ends are the service's default (30 days to now).
  let from = $state("");
  let to = $state("");

  let windowSeq = 0;

  async function showWindow() {
    const seq = ++windowSeq;
    error = null;
    try {
      const window = { from, to };
      const [nextPack, nextAttainment, nextOutcomes] = await Promise.all([
        executivePack(window),
        slaAttainment(window),
        leadershipOutcomes(window).catch(() => null),
      ]);
      if (seq === windowSeq) {
        pack = nextPack;
        attainment = nextAttainment;
        outcomes = nextOutcomes;
      }
    } catch (cause) {
      if (seq === windowSeq) error = errorMessage(cause);
    }
  }
  let error = $state<string | null>(null);

  $effect(() => {
    const seq = ++windowSeq;
    let active = true;
    void (async () => {
      try {
        const nextPack = await executivePack();
        if (active && seq === windowSeq) pack = nextPack;
        const aging = await staleDeals();
        if (!active) return;
        stale = aging.deals.filter((deal) => deal.stale);
        staleDerivation = aging.derivation;
        findings = (await pipelineHygiene()).findings;
        if (!active) return;
        try {
          trends = await forecastTrends();
        } catch (cause) {
          if (!hidesDeals(cause)) throw cause;
          trendsRefused = true;
        }
        const nextAttainment = await slaAttainment();
        if (active && seq === windowSeq) attainment = nextAttainment;
        const nextOutcomes = await leadershipOutcomes().catch(() => null);
        if (active && seq === windowSeq) outcomes = nextOutcomes;
      } catch (cause) {
        if (active && seq === windowSeq) error = errorMessage(cause);
      }
    })();
    return () => {
      active = false;
    };
  });

  const staleColumns = $derived([
    { id: "deal", header: t("col.deal") },
    { id: "stage", header: t("deal.stage") },
    { id: "days", kind: "number", total: "avg", header: t("col.daysInStage") },
    { id: "amount", kind: "money", header: t("common.amount"), accessor: (r: Record<string, unknown>) => r.amount_minor, format: (_v: unknown, r: Record<string, unknown>) => String(r.amount) },
  ]);
  const staleRows = $derived(
    stale.map((d) => ({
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
    findings.map((f, index) => ({ id: String(index), rule: f.rule, detail: f.detail })),
  );
  const attainmentColumns = $derived([
    { id: "ticket", header: t("col.ticket") },
    { id: "measure", header: t("col.measure") },
    { id: "due", kind: "timestamp", header: t("col.dueAt") },
    { id: "outcome", kind: "chip", header: t("col.outcome") },
  ]);
  const attainmentRows = $derived(
    (attainment?.deadlines ?? []).map((d) => ({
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
    (trends?.series ?? []).map((snap) => ({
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
    (outcomes?.breached ?? []).map((b) => ({
      id: b.pid,
      title: b.title,
      status: b.status,
      metric: b.overdue_hours,
    })),
  );
  const reopenedOutcomeRows = $derived(
    (outcomes?.reopened ?? []).map((r) => ({
      id: r.pid,
      title: r.title,
      status: r.status,
      metric: r.reopen_count,
    })),
  );
  const stuckOutcomeRows = $derived(
    (outcomes?.stuck ?? []).map((s) => ({
      id: s.pid,
      title: s.title,
      status: s.status,
      metric: s.idle_days,
    })),
  );
  const oldestOpenRows = $derived(
    (outcomes?.oldest_open ?? []).map((o) => ({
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
    (outcomes?.themes_returned.themes ?? []).map((th) => ({
      id: th.key,
      label: th.label,
      count: th.count,
      closed_with_action: th.closed_with_action,
    })),
  );
</script>

<svelte:head><title>{t("nav.executive")} — CRM</title></svelte:head>

<h1>{t("nav.executive")}</h1>
{#if error}<p class="error" data-testid="error">{error}</p>{/if}

<form
  class="panel"
  onsubmit={(event) => {
    event.preventDefault();
    void showWindow();
  }}
  data-testid="exec-window-form"
>
  <label>{t("rpt.from")} <input type="date" bind:value={from} data-testid="exec-from" /></label>
  <label>{t("rpt.to")} <input type="date" bind:value={to} data-testid="exec-to" /></label>
  <button type="submit" data-testid="exec-show">{t("attr.run")}</button>
</form>

{#if outcomes}
  <h2>{t("exec.outcomes")}</h2>
  <p class="muted" data-testid="exec-outcomes-note">
    {outcomes.derivation}
    {#if outcomes.as_of}· {t("rpt.asOf")}: {formatDateTime(outcomes.as_of)}{/if}
  </p>
  <section class="tiles" data-testid="exec-outcomes-tiles">
    <div class="tile"><strong>{outcomes.breached_count}</strong><span>{t("ticket.breached")}</span></div>
    <div class="tile"><strong>{outcomes.reopened_count}</strong><span>{t("exec.reopened")}</span></div>
    <div class="tile"><strong>{outcomes.stuck_count}</strong><span>{t("ticket.stuck")}</span></div>
    <div class="tile"><strong>{outcomes.oldest_open_count}</strong><span>{t("exec.oldestOpen")}</span></div>
    <div class="tile"><strong>{outcomes.themes_returned.themes.length}</strong><span>{t("exec.themesReturned")}</span></div>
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
  {#if returningThemeRows.length > 0 || outcomes.themes_returned.suppressed > 0}
    <h3>{t("exec.themesReturned")}</h3>
    {#if outcomes.themes_returned.suppressed > 0}
      <p class="muted small">{t("ticket.themeSuppressed")}: {outcomes.themes_returned.suppressed}</p>
    {/if}
    <DataTable label={t("exec.themesReturned")} columns={returningThemeColumns} rows={returningThemeRows} testid="exec-outcomes-themes" />
  {/if}
{/if}

{#if pack}
  <p class="muted" data-testid="exec-window">
    {tf("exec.window", { range: formatDateRange(pack.window.from, pack.window.to) })} · {pack.note}
    {#if pack.as_of}· {t("rpt.asOf")}: {formatDateTime(pack.as_of)}{/if}
  </p>
  <section class="tiles" data-testid="exec-tiles">
    <div class="tile"><strong>{pack.deals_won}</strong><span>{t("exec.won")}</span></div>
    <div class="tile"><strong>{pack.deals_lost}</strong><span>{t("exec.lost")}</span></div>
    <div class="tile"><strong>{pack.new_leads}</strong><span>{t("exec.newLeads")}</span></div>
    <div class="tile"><strong>{pack.tickets_opened}</strong><span>{t("exec.ticketsOpened")}</span></div>
    <div class="tile"><strong>{pack.tickets_resolved}</strong><span>{t("exec.resolved")}</span></div>
    <div class="tile"><strong>{pack.consent_withdrawals}</strong><span>{t("exec.consentWithdrawals")}</span></div>
  </section>
  <p data-testid="exec-won-value">
    {t("exec.wonValue")}
    {#if pack.won_value_by_currency_minor === null}
      <span class="muted">—</span>
    {:else}
      {#each Object.entries(pack.won_value_by_currency_minor) as [currency, minor] (currency)}
        <strong>{money(minor, currency, i18n.locale)}</strong>&nbsp;<wbr />
      {:else}
        <span class="muted">{t("exec.noneInWindow")}</span>
      {/each}
    {/if}
  </p>
  {#if Object.keys(pack.lost_reasons).length > 0}
    <p data-testid="exec-lost-reasons">
      {t("exec.lostReasons")}
      {#each Object.entries(pack.lost_reasons) as [reason, count] (reason)}
        {reason} ({count})&nbsp;
      {/each}
    </p>
  {/if}
{/if}

{#if attainment}
  <h2>{t("exec.attainment")}</h2>
  <p class="muted">
    {attainment.derivation}
    {#if attainment.as_of}· {t("rpt.asOf")}: {formatDateTime(attainment.as_of)}{/if}
  </p>
  <section class="tiles" data-testid="exec-attainment">
    {#each [["exec.firstResponseMet", attainment.first_response], ["exec.resolutionMet", attainment.resolution]] as const as [label, m] (label)}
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

{#if stale.length > 0}
  <h2>{t("exec.stale")}</h2>
  <p class="muted">{staleDerivation}</p>
  <DataTable label={t("exec.stale")} columns={staleColumns} rows={staleRows} testid="exec-stale" />
{/if}

<h2>{t("exec.hygiene")}</h2>
<DataTable
  label={t("exec.hygiene")}
  columns={hygieneColumns}
  rows={hygieneRows}
  testid="exec-hygiene"
  empty={t("exec.noFindings")}
/>

{#if trends}
  <h2>{t("exec.trend")}</h2>
  <p class="muted">
    {trends.note}
    {#if trends.as_of}· {t("rpt.asOf")}: {formatDateTime(trends.as_of)}{/if}
  </p>
  <DataTable
    label={t("exec.trend")}
    columns={trendColumns}
    rows={trendRows}
    testid="exec-trends"
    empty={t("exec.noSnapshots")}
  />
{:else if trendsRefused}
  <h2>{t("exec.trend")}</h2>
  <p data-testid="exec-trends-refused">{t("exec.trendHidden")}</p>
{/if}
