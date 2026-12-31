<!--
  Reports (`/reports`): count records, or add up deal amounts, grouped by one field (CRM-R48).
  Everything is chosen from the service's closed lists and computed there; a sum is always shown
  per currency. A report can be saved, and shared like a saved view.
-->
<script lang="ts">
  import { money } from "#lib/money.js";
  import { errorMessage } from "#lib/errors.js";
  import { resource } from "#lib/resource.svelte.js";
  import {
    organizationSettings,
    setOrganizationSettings,
    deleteReport,
    listReports,
    runReport,
    runSavedReport,
    saveReport,
    type ReportResult,
    type ReportSpec,
  } from "#lib/api/crm.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import { i18n, t, tf, tn } from "#lib/i18n.svelte.js";
  import { formatDate, formatDateTime, formatDecimalText } from "#lib/locale-format.js";

  function periods(base: string): string[] {
    return [`${base}_month`, `${base}_fiscal_quarter`, `${base}_fiscal_year`];
  }
  const isPeriod = (f: string) => /_(month|fiscal_quarter|fiscal_year)$/.test(f);
  const monthName = (month: number) =>
    new Intl.DateTimeFormat(i18n.locale, { month: "long", timeZone: "UTC" }).format(
      new Date(Date.UTC(2026, month - 1, 1)),
    );

  // What the service lets each kind be grouped and filtered by.
  const FIELDS: Record<ReportSpec["kind"], string[]> = {
    // Each period is a month, a fiscal quarter or a fiscal year, in the organization's calendar (CRM-T171).
    contact: ["status", "marketing_consent", "account_tier", "owner", ...periods("created"), "tag"],
    account: ["tier", "industry", "owner", ...periods("created"), "tag"],
    lead: ["source", "status", "owner", ...periods("created"), "tag"],
    deal: ["stage", "state", "currency", "pipeline", "owner", ...periods("created"), ...periods("closed"), "tag"],
    ticket: ["status", "priority", "channel", "assignee", ...periods("opened")],
  };
  const KIND_LABEL = {
    contact: "nav.contacts",
    account: "nav.accounts",
    lead: "nav.leads",
    deal: "nav.deals",
    ticket: "nav.tickets",
  } as const;
  const field = (name: string) => t(`rpt.field.${name}` as never);

  let kind = $state<ReportSpec["kind"]>("lead");
  let groupBy = $state("source");
  let measure = $state<ReportSpec["measure"]>("count");
  let filterField = $state("");
  let filterValues = $state("");
  // The form edits one filter; the others of a saved report are kept, shown and can be taken off.
  let otherFilters = $state<Record<string, string[]>>({});
  let from = $state("");
  let to = $state("");
  let convertTo = $state("");
  let rateDate = $state("");
  let closeDay = $state(false);
  let name = $state("");
  let shared = $state(false);
  let result = $state<ReportResult | null>(null);
  let error = $state<string | null>(null);

  const saved = resource(listReports);
  // The organization's calendar (CRM-T171): anyone may read it, an administrator may set it.
  const calendar = resource(organizationSettings);
  let zoneInput = $state("");
  let startMonth = $state(1);
  // After how many days an open deal with no stage move or activity is stalled (CRM-R4).
  let stalledDays = $state(14);
  let senderName = $state("");
  let postalAddress = $state("");
  let contactLink = $state("");
  let savingSettings = $state(false);
  let calendarError = $state<string | null>(null);
  $effect(() => {
    if (calendar.value) {
      zoneInput = calendar.value.time_zone;
      startMonth = calendar.value.fiscal_year_start_month;
      stalledDays = calendar.value.stalled_after_days;
      senderName = calendar.value.sender_name ?? "";
      postalAddress = calendar.value.postal_address ?? "";
      contactLink = calendar.value.contact_link ?? "";
    }
  });
  async function saveCalendar(event: SubmitEvent) {
    event.preventDefault();
    const current = calendar.value;
    if (!current || savingSettings) return;
    savingSettings = true;
    calendarError = null;
    try {
      calendar.value = await setOrganizationSettings({
        time_zone: zoneInput.trim(),
        fiscal_year_start_month: Number(startMonth),
        stalled_after_days: Number(stalledDays),
        ...(senderName !== (current.sender_name ?? "") && { sender_name: senderName || null }),
        ...(postalAddress !== (current.postal_address ?? "") && { postal_address: postalAddress || null }),
        ...(contactLink !== (current.contact_link ?? "") && { contact_link: contactLink || null }),
      });
    } catch (cause) {
      calendarError = errorMessage(cause);
    } finally {
      savingSettings = false;
    }
  }
  const reports = $derived(saved.value ?? []);

  // A kind change picks a grouping that kind has, and drops what it cannot do.
  $effect(() => {
    if (!FIELDS[kind].includes(groupBy)) groupBy = FIELDS[kind][0]!;
    if (kind !== "deal") measure = "count";
    if (filterField && !FIELDS[kind].includes(filterField)) filterField = "";
    const others = Object.entries(otherFilters);
    const kept = others.filter(([name]) => FIELDS[kind].includes(name));
    if (kept.length < others.length) otherFilters = Object.fromEntries(kept);
  });

  const filter = $derived.by<Record<string, string[]>>(() => {
    const values = filterValues
      .split(",")
      .map((v) => v.trim())
      .filter(Boolean);
    return filterField && values.length
      ? { [filterField]: values, ...otherFilters }
      : { ...otherFilters };
  });

  // An open deal has no close day, so the choice needs the report limited to won or lost deals.
  const closedOnly = $derived(
    !!filter.state?.length && filter.state.every((v) => ["won", "lost"].includes(v.toLowerCase())),
  );

  $effect(() => {
    if (!closedOnly) closeDay = false;
  });

  function spec(): ReportSpec {
    const byCloseDay = closedOnly && closeDay;
    return {
      kind,
      group_by: groupBy,
      measure,
      filter,
      from: from || null,
      to: to || null,
      convert_to: measure === "sum_amount" && convertTo ? convertTo.trim().toUpperCase() : null,
      rate_date:
        measure === "sum_amount" && convertTo && rateDate && !byCloseDay ? rateDate : null,
      rate_basis: measure === "sum_amount" && convertTo && byCloseDay ? "close_day" : null,
    };
  }

  function load(s: ReportSpec) {
    kind = s.kind;
    groupBy = s.group_by;
    measure = s.measure;
    const [first, ...others] = Object.entries(s.filter);
    filterField = first?.[0] ?? "";
    filterValues = first?.[1].join(", ") ?? "";
    otherFilters = Object.fromEntries(others);
    from = s.from ?? "";
    to = s.to ?? "";
    convertTo = s.convert_to ?? "";
    rateDate = s.rate_date ?? "";
    closeDay = s.rate_basis === "close_day";
  }

  let runSeq = 0;

  async function run() {
    const seq = ++runSeq;
    error = null;
    try {
      const next = await runReport(spec());
      if (seq === runSeq) result = next;
    } catch (cause) {
      if (seq === runSeq) {
        result = null;
        error = errorMessage(cause);
      }
    }
  }

  async function open(pid: string, s: ReportSpec) {
    const seq = ++runSeq;
    error = null;
    load(s);
    try {
      const next = await runSavedReport(pid);
      if (seq === runSeq) result = next;
    } catch (cause) {
      if (seq === runSeq) {
        result = null;
        error = errorMessage(cause);
      }
    }
  }

  async function save() {
    error = null;
    try {
      await saveReport({ name, spec: spec(), shared });
      name = "";
      await saved.reload();
    } catch (cause) {
      error = errorMessage(cause);
    }
  }

  function dropFilter(name: string) {
    otherFilters = Object.fromEntries(Object.entries(otherFilters).filter(([key]) => key !== name));
  }

  async function remove(pid: string) {
    error = null;
    try {
      await deleteReport(pid);
      await saved.reload();
    } catch (cause) {
      error = errorMessage(cause);
    }
  }

  // The bars are scaled within one currency, so one never dwarfs another.
  const widest = $derived((currency: string | null) =>
    Math.max(1, ...(result?.rows ?? []).filter((r) => r.currency === currency).map((r) => r.value)),
  );
  // A count has no currency and shows as a plain number.
  const amount = (minor: number | string, currency: string | null) =>
    currency ? money(minor, currency, i18n.locale) : String(minor);
</script>

<h1>{t("rpt.title")}</h1>
<p class="muted">{t("rpt.hint")}</p>

<form
  class="panel"
  data-testid="report-form"
  onsubmit={(e) => {
    e.preventDefault();
    void run();
  }}
>
  <label>
    {t("rpt.kind")}
    <select bind:value={kind} data-testid="report-kind">
      {#each Object.entries(KIND_LABEL) as [value, key] (value)}
        <option {value}>{t(key)}</option>
      {/each}
    </select>
  </label>
  <label>
    {t("rpt.groupBy")}
    <select bind:value={groupBy} data-testid="report-group">
      {#each FIELDS[kind] as option (option)}<option value={option}>{field(option)}</option>{/each}
    </select>
  </label>
  {#if kind === "deal"}
    <label>
      {t("rpt.measure")}
      <select bind:value={measure} data-testid="report-measure">
        <option value="count">{t("rpt.measure.count")}</option>
        <option value="sum_amount">{t("rpt.measure.sum_amount")}</option>
      </select>
    </label>
  {/if}
  <label>
    {t("rpt.filterField")}
    <select bind:value={filterField} data-testid="report-filter-field">
      <option value=""></option>
      {#each FIELDS[kind].filter((f) => !isPeriod(f) && !(f in otherFilters)) as option (option)}
        <option value={option}>{field(option)}</option>
      {/each}
    </select>
  </label>
  {#if filterField}
    <label>
      {t("rpt.filterValues")}
      <input bind:value={filterValues} data-testid="report-filter-values" />
    </label>
  {/if}
  {#if Object.keys(otherFilters).length > 0}
    <p data-testid="report-other-filters">
      {#each Object.entries(otherFilters) as [name, values] (name)}
        <span class="chip">
          {field(name)}: {values.join(", ")}
          <button
            type="button"
            aria-label={`${t("rpt.delete")}: ${field(name)}`}
            onclick={() => dropFilter(name)}>×</button
          >
        </span>
      {/each}
    </p>
  {/if}
  {#if kind === "deal" && measure === "sum_amount"}
    <label>
      {t("rpt.convertTo")}
      <input bind:value={convertTo} maxlength="3" size="4" data-testid="report-convert" />
    </label>
    {#if convertTo}
      <label>
        {t("rpt.rateDate")}
        <input
          type="date"
          bind:value={rateDate}
          disabled={closeDay}
          data-testid="report-rate-date"
        />
      </label>
      <label>
        <input
          type="checkbox"
          bind:checked={closeDay}
          disabled={!closedOnly}
          data-testid="report-close-day"
        />
        {t("clv.closeDay")}
      </label>
    {/if}
  {/if}
  <label>{t("rpt.from")} <input type="date" bind:value={from} /></label>
  <label>{t("rpt.to")} <input type="date" bind:value={to} /></label>
  <button type="submit" data-testid="report-run">{t("rpt.run")}</button>
</form>

{#if error}<p class="error" role="alert" data-testid="report-error">{error}</p>{/if}

{#if result}
  <div class="panel" data-testid="report-result">
    <p class="muted">
      {t("rpt.asOf")}: {formatDateTime(result.as_of)}
    </p>
    {#if result.time_zone}
      <p class="muted small" data-testid="report-periods">
        {tf("rpt.periodsIn", { zone: result.time_zone, month: monthName(result.fiscal_year_start_month) })}
      </p>
    {/if}
    {#if result.rows.length === 0}
      <p data-testid="report-none">{t("rpt.none")}</p>
    {:else}
      <table>
        <thead>
          <tr>
            <th>{t("rpt.group")}</th>
            {#if result.spec.measure === "sum_amount"}<th>{t("rpt.currency")}</th>{/if}
            <th>{t("rpt.value")}</th>
            <th></th>
          </tr>
        </thead>
        <tbody>
          {#each result.rows as row, i (i)}
            <tr data-testid="report-row">
              <td>{row.group}</td>
              {#if result.spec.measure === "sum_amount"}<td>{row.currency}</td>{/if}
              <td>
                {result.spec.measure === "sum_amount" ? amount(row.value_text ?? row.value, row.currency) : row.value}
              </td>
              <td aria-hidden="true">
                <span class="bar" style:width={`${(row.value / widest(row.currency)) * 8}rem`}></span>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
    {#if result.truncated}<p class="muted">{t("rpt.truncated")}</p>{/if}
    {#if result.suppressed > 0}
      <p class="muted" data-testid="rpt-suppressed">
        {tn("rpt.suppressed", result.suppressed, { count: result.suppressed, min: result.min_cell_size })}
      </p>
    {/if}
    {#if result.rates.length > 0}
      <p class="muted small" data-testid="report-rates">
        {t("rpt.ratesUsed")}{result.rate_date ? ` (${formatDate(result.rate_date)})` : ""}:
        {#each result.rates as used ([used.from, used.effective_on, used.inverted].join("|"))}
          <span class="chip">
            1 {used.from} = {formatDecimalText(used.rate)} {used.to}, {formatDate(used.effective_on)}, {used.source}
            {#if used.inverted}({t("rpt.inverted")}){/if}
          </span>
        {/each}
      </p>
    {/if}
    {#if result.unconverted.length > 0}
      <p data-testid="report-unconverted">
        {t("rpt.unconverted")}:
        {#each result.unconverted as left (left.currency)}
          <span class="chip">{left.currency}: {amount(left.amount_minor_text ?? left.amount_minor, left.currency)}</span>
        {/each}
        <span class="muted small">{t("rpt.unconvertedHint")}</span>
      </p>
    {/if}
    <p class="muted small">{result.note}</p>
  </div>

  <form
    class="panel"
    data-testid="report-save-form"
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <label>{t("rpt.name")} <input bind:value={name} required data-testid="report-name" /></label>
    <label><input type="checkbox" bind:checked={shared} /> {t("rpt.shared")}</label>
    <button type="submit" data-testid="report-save">{t("rpt.save")}</button>
  </form>
{/if}

<h2>{t("rpt.saved")}</h2>
{#if saved.error}
  <LoadError error={saved.error} testid="report-list-error" />
{:else if saved.value && reports.length === 0}
  <p class="muted">{t("rpt.noSaved")}</p>
{:else}
  <ul data-testid="report-list">
    {#each reports as report (report.pid)}
      <li>
        <button type="button" onclick={() => void open(report.pid, report.spec)}>{report.name}</button>
        {#if report.shared}<span class="chip">{t("rpt.shared")}</span>{/if}
        {#if report.mine}
          <button type="button" onclick={() => void remove(report.pid)}>{t("rpt.delete")}</button>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

<h2 id="org-title">{t("org.calendar")}</h2>
<form class="panel" onsubmit={saveCalendar} data-testid="org-calendar">
  <fieldset aria-labelledby="org-title" disabled={savingSettings || !calendar.value}>
    <label>
      {t("org.timeZone")}
      <input bind:value={zoneInput} maxlength="64" data-testid="org-zone" />
    </label>
    <label>
      {t("org.fiscalStart")}
      <select bind:value={startMonth} data-testid="org-fiscal-start">
        {#each [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] as month (month)}
          <option value={month}>{monthName(month)}</option>
        {/each}
      </select>
    </label>
    <label>
      {t("org.stalledAfter")}
      <input type="number" min="1" max="365" step="1" bind:value={stalledDays} data-testid="org-stalled-days" />
    </label>
    <label>
      {t("org.senderName")}
      <input bind:value={senderName} data-testid="org-sender-name" />
    </label>
    <label>
      {t("org.postalAddress")}
      <textarea rows="3" bind:value={postalAddress} data-testid="org-postal-address"></textarea>
    </label>
    <label>
      {t("org.contactLink")}
      <input bind:value={contactLink} data-testid="org-contact-link" />
    </label>
    <button type="submit" data-testid="org-save">{t("org.save")}</button>
  </fieldset>
  {#if calendar.value}
    <p class="muted small" data-testid="org-today">{tf("org.today", { date: formatDate(calendar.value.today) })}</p>
  {/if}
  {#if calendarError || calendar.error}
    <p class="error" role="alert" data-testid="org-error">{calendarError ?? calendar.error}</p>
  {/if}
</form>

<style>
  fieldset {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 16rem), 1fr));
    gap: 0.8rem;
    align-items: start;
    min-width: 0;
    border: 0;
    padding: 0;
    margin: 0;
  }
  fieldset label {
    display: grid;
    min-width: 0;
    gap: 0.3rem;
  }
  fieldset :is(input, textarea, select) {
    min-width: 0;
    font: inherit;
  }
  fieldset button {
    grid-column: 1 / -1;
    justify-self: start;
  }
  .bar {
    display: inline-block;
    height: 0.75rem;
    background: var(--accent);
    border-radius: 2px;
    vertical-align: middle;
  }
</style>
