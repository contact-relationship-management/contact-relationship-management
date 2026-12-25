<!--
  SLA policies (`/sla-policies`): the times promised to a ticket of each priority (CRM-R11). A
  priority has at most one policy, so the form offers only the priorities without one. A change
  sends only what was changed (CRM-T438). A policy may count its targets on a business calendar, made
  on `/business-calendars` (CRM-T441).
-->
<script lang="ts">
  import { errorMessage, fieldErrors } from "#lib/errors.js";
  import { resource } from "#lib/resource.svelte.js";
  import {
    createSlaPolicy,
    deleteSlaPolicy,
    listBusinessCalendars,
    listSlaPolicies,
    setSlaPolicyCalendar,
    updateSlaPolicy,
    type SlaPolicy,
    type SlaPolicyInput,
    type WaitLimitAction,
  } from "#lib/api/crm.js";
  import { t } from "#lib/i18n.svelte.js";
  import { formatNumber } from "#lib/locale-format.js";

  const PRIORITIES = ["urgent", "high", "normal", "low"];
  const ACTIONS = {
    flag: "sla.action.flag",
    resolve: "sla.action.resolve",
    escalate: "sla.action.escalate",
  } as const;

  const list = resource(listSlaPolicies);
  const calendarList = resource(listBusinessCalendars);
  const calendars = $derived(calendarList.value ?? []);
  const clockOf = (policy: SlaPolicy) =>
    policy.calendar_pid === null
      ? t("sla.clock.all")
      : (calendars.find((c) => c.pid === policy.calendar_pid)?.name ?? t("sla.clock.calendar"));
  const policies = $derived(
    [...(list.value ?? [])].sort((a, b) => PRIORITIES.indexOf(a.priority) - PRIORITIES.indexOf(b.priority)),
  );
  const free = $derived(PRIORITIES.filter((p) => !policies.some((policy) => policy.priority === p)));

  let editing = $state<SlaPolicy | null>(null);
  let chosen = $state("");
  const priority = $derived(editing?.priority ?? (free.includes(chosen) ? chosen : (free[0] ?? "")));
  // An emptied number input reads as `null` (or `undefined` before it is first typed in).
  let first = $state<number | null | undefined>(null);
  let resolution = $state<number | null | undefined>(null);
  let maxWait = $state<number | null | undefined>(null);
  let action = $state<WaitLimitAction>("flag");
  let escalateTo = $state("");
  let autoClose = $state<number | null | undefined>(null);
  /** The calendar's pid; blank for round the clock. */
  let clock = $state("");
  let busy = $state(false);
  let error = $state<string | null>(null);
  let problems = $state<Record<string, string>>({});

  function fill(policy: SlaPolicy | null) {
    editing = policy;
    first = policy?.first_response_minutes ?? null;
    resolution = policy?.resolution_minutes ?? null;
    maxWait = policy?.max_wait_minutes ?? null;
    action = policy?.wait_limit_action ?? "flag";
    escalateTo = policy?.escalate_to ?? "";
    autoClose = policy?.auto_close_days ?? null;
    clock = policy?.calendar_pid ?? "";
    error = null;
    problems = {};
  }

  async function save() {
    if (busy || !first || !resolution) return;
    error = null;
    problems = {};
    if (first > resolution) {
      error = t("sla.order");
      return;
    }
    // Without a limit there is nothing to act on.
    const acts = maxWait ? action : "flag";
    const typed: SlaPolicyInput = {
      priority,
      first_response_minutes: first,
      resolution_minutes: resolution,
      max_wait_minutes: maxWait || null,
      wait_limit_action: acts,
      escalate_to: acts === "escalate" ? escalateTo.trim() : null,
      auto_close_days: autoClose || null,
    };
    busy = true;
    let savedTargets = false;
    try {
      if (editing) {
        const before = editing;
        const change = Object.fromEntries(
          Object.entries(typed).filter(([key, value]) => value !== before[key as keyof SlaPolicyInput]),
        );
        // The calendar has its own route. What the first call saved is kept as saved, so a second try
        // sends only the rest.
        if (Object.keys(change).length > 0) {
          editing = await updateSlaPolicy(before.pid, change);
          savedTargets = true;
        }
        if (clock !== (before.calendar_pid ?? "")) await setSlaPolicyCalendar(before.pid, clock || null);
      } else {
        await createSlaPolicy({ ...typed, calendar_pid: clock || null });
      }
      fill(null);
      await list.reload();
    } catch (cause) {
      if (savedTargets) await list.reload();
      problems = fieldErrors(cause);
      error = errorMessage(cause);
    } finally {
      busy = false;
    }
  }

  async function remove(policy: SlaPolicy) {
    if (busy || !confirm(t("sla.removeConfirm"))) return;
    error = null;
    busy = true;
    try {
      await deleteSlaPolicy(policy.pid);
      if (editing?.pid === policy.pid) fill(null);
      await list.reload();
    } catch (cause) {
      error = errorMessage(cause);
    } finally {
      busy = false;
    }
  }
</script>

<h1>{t("nav.slaPolicies")}</h1>
<p class="muted">{t("sla.hint")} <a href="/business-calendars">{t("nav.businessCalendars")}</a></p>

{#if error}<p class="error" role="alert" data-testid="sla-error">{error}</p>{/if}

{#if calendarList.error}<p class="error" role="alert">{t("sla.clock")}: {calendarList.error}</p>{/if}
{#if list.error}
  <p class="error" data-testid="error">{t("common.error")}: {list.error}</p>
{:else if list.value === null}
  <p class="muted">{t("common.loading")}</p>
{:else}
  {#if editing || free.length > 0}
    <form
      class="panel"
      data-testid="sla-form"
      onsubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      {#if editing}
        <p><strong>{t("ticket.priority")}: {editing.priority}</strong></p>
      {:else}
        <label>
          {t("ticket.priority")}
          <select bind:value={() => priority, (value) => (chosen = value)} data-testid="sla-priority">
            {#each free as option (option)}<option value={option}>{option}</option>{/each}
          </select>
        </label>
      {/if}
      <label>
        {t("sla.firstResponse")}
        <input type="number" min="1" step="1" required bind:value={first} data-testid="sla-first" />
      </label>
      <label>
        {t("sla.resolution")}
        <input type="number" min="1" step="1" required bind:value={resolution} data-testid="sla-resolution" />
      </label>
      {#if calendars.length > 0}
        <label>
          {t("sla.clock")}
          <select bind:value={clock} data-testid="sla-clock">
            <option value="">{t("sla.clock.all")}</option>
            {#each calendars as calendar (calendar.pid)}<option value={calendar.pid}>{calendar.name}</option>{/each}
          </select>
        </label>
      {/if}
      <label>
        {t("sla.maxWait")}
        <input type="number" min="1" step="1" bind:value={maxWait} data-testid="sla-wait" />
      </label>
      {#if maxWait}
        <label>
          {t("sla.action")}
          <select bind:value={action} data-testid="sla-action">
            {#each Object.entries(ACTIONS) as [value, text] (value)}<option {value}>{t(text)}</option>{/each}
          </select>
        </label>
        {#if action === "escalate"}
          <label>
            {t("sla.escalateTo")}
            <input
              required
              bind:value={escalateTo}
              data-testid="sla-escalate"
              aria-invalid={problems.escalate_to ? "true" : undefined}
            />
            {#if problems.escalate_to}<span class="error small">{problems.escalate_to}</span>{/if}
          </label>
        {/if}
      {/if}
      <label>
        {t("sla.autoClose")}
        <input type="number" min="1" max="365" step="1" bind:value={autoClose} data-testid="sla-close" />
      </label>
      <button type="submit" disabled={busy} data-testid="sla-save">
        {editing ? t("sla.save") : t("sla.add")}
      </button>
      {#if editing}
        <button type="button" disabled={busy} onclick={() => fill(null)}>{t("sla.cancel")}</button>
      {/if}
    </form>
  {:else}
    <p class="muted" data-testid="sla-all-set">{t("sla.allSet")}</p>
  {/if}

  {#if policies.length === 0}
    <p class="muted" data-testid="sla-none">{t("sla.none")}</p>
  {:else}
    <div class="table-scroll">
      <table data-testid="sla-list">
        <thead>
          <tr>
            <th>{t("ticket.priority")}</th>
            <th>{t("sla.firstResponse")}</th>
            <th>{t("sla.resolution")}</th>
            <th>{t("sla.clock")}</th>
            <th>{t("sla.maxWait")}</th>
            <th>{t("sla.action")}</th>
            <th>{t("sla.autoClose")}</th>
            <th>{t("common.actions")}</th>
          </tr>
        </thead>
        <tbody>
          {#each policies as policy (policy.pid)}
            <tr data-testid="sla-row">
              <td><span class="chip">{policy.priority}</span></td>
              <td>{formatNumber(policy.first_response_minutes)}</td>
              <td>{formatNumber(policy.resolution_minutes)}</td>
              <td>{clockOf(policy)}</td>
              <td>{policy.max_wait_minutes === null ? "" : formatNumber(policy.max_wait_minutes)}</td>
              <td>
                {#if policy.max_wait_minutes !== null}
                  {t(ACTIONS[policy.wait_limit_action])}
                  {#if policy.escalate_to}<code>{policy.escalate_to}</code>{/if}
                {/if}
              </td>
              <td>{policy.auto_close_days === null ? "" : formatNumber(policy.auto_close_days)}</td>
              <td>
                <button type="button" disabled={busy} onclick={() => fill(policy)}>{t("sla.change")}</button>
                <button type="button" disabled={busy} onclick={() => void remove(policy)}>{t("sla.remove")}</button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
{/if}
