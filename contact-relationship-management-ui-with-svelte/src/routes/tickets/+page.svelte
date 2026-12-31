<script lang="ts">
  import { untrack } from "svelte";
  import ViewBar from "#lib/components/ViewBar.svelte";
  import { applyFilter, applyShape } from "#lib/views.js";
  import type { SavedView } from "#lib/api/crm.js";
  import { errorMessage } from "#lib/errors.js";
  import { resource } from "#lib/resource.svelte.js";
  import {
    assignTicket,
    listTickets,
    setTicketTheme,
    ticketCustomerReply,
    ticketDetail,
    ticketReference,
    ticketStatus,
    MASKED,
    ticketSuggestions,
    ticketThemeRecurrence,
    ticketThemes,
    upsertTicketTheme,
    stuckTickets,
  } from "#lib/api/crm.js";
  import { breachedCount, slaBreached } from "#lib/format.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import LoadError from "#lib/components/LoadError.svelte";
  import { t } from "#lib/i18n.svelte.js";
  import { arrow, formatDateTime } from "#lib/locale-format.js";

  /** The forward move(s) a ticket offers per status. */
  const NEXT: Record<string, string[]> = {
    open: ["pending", "resolved"],
    pending: ["open", "resolved"],
    resolved: ["closed", "open"],
    closed: [],
  };

  const list = resource(listTickets);
  const tickets = $derived(list.value);
  const error = $derived(list.error);
  let selectedPid = $state<string | null>(null);
  let actionError = $state<string | null>(null);

  const suggestions = resource(() => (selectedPid ? ticketSuggestions(selectedPid) : Promise.resolve([])));
  const suggested = $derived(suggestions.value ?? []);

  const detail = resource(async () => {
    const pid = selectedPid;
    return pid ? { pid, ...(await ticketDetail(pid)) } : null;
  });
  const movements = $derived(detail.value?.movements ?? []);
  type HandoverDraft = { pid: string; to: string; team: string; reason: string; busy: boolean };
  let handover = $state<HandoverDraft | null>(null);

  function cancelHandover() {
    handover = null;
    actionError = null;
  }

  const themesList = resource(ticketThemes);
  const recurrence = resource(() => ticketThemeRecurrence());
  // The theme form holds what is stored: the service overwrites all three fields together, so
  // there is no form until the ticket has been read (CRM-T545).
  type ThemeForm = {
    pid: string;
    stored: string;
    key: string;
    action: string;
    closedOn: string | null;
    hidden: boolean;
  };
  let themeForm = $state<ThemeForm | null>(null);
  $effect(() => {
    const read = detail.value;
    if (!read || read.pid !== selectedPid || untrack(() => themeForm?.pid) === read.pid) return;
    themeForm = {
      pid: read.pid,
      stored: read.theme?.theme_key ?? "",
      key: read.theme?.theme_key ?? "",
      action: read.theme?.action ?? "",
      closedOn: read.theme?.closed_on ?? null,
      hidden: read.theme?.action === MASKED,
    };
  });
  let themeBusy = $state(false);
  let themeError = $state<string | null>(null);
  let newThemeKey = $state("");
  let newThemeLabel = $state("");
  let newThemeBusy = $state(false);
  let newThemeError = $state<string | null>(null);

  async function saveNewTheme() {
    if (newThemeBusy || !newThemeKey.trim() || !newThemeLabel.trim()) return;
    newThemeError = null;
    newThemeBusy = true;
    try {
      await upsertTicketTheme({
        key: newThemeKey.trim(),
        label: newThemeLabel.trim(),
        active: true,
      });
      newThemeKey = "";
      newThemeLabel = "";
      await Promise.all([themesList.reload(), recurrence.reload()]);
    } catch (cause) {
      newThemeError = errorMessage(cause);
    } finally {
      newThemeBusy = false;
    }
  }

  async function toggleThemeActive(th: { key: string; label: string; active: boolean }) {
    if (newThemeBusy) return;
    newThemeError = null;
    newThemeBusy = true;
    try {
      await upsertTicketTheme({
        key: th.key,
        label: th.label,
        active: !th.active,
      });
      await Promise.all([themesList.reload(), recurrence.reload()]);
    } catch (cause) {
      newThemeError = errorMessage(cause);
    } finally {
      newThemeBusy = false;
    }
  }

  const themeColumns = $derived([
    { id: "label", header: t("common.name") },
    { id: "count", kind: "number", header: t("rpt.measure.count") },
    { id: "open", kind: "number", header: t("common.status") },
    { id: "closed_with_action", kind: "number", header: t("ticket.themeAction") },
  ]);
  const themeRows = $derived(
    (recurrence.value?.themes ?? []).map((th) => ({
      id: th.key,
      label: th.label,
      count: th.count,
      open: th.open,
      closed_with_action: th.closed_with_action,
    })),
  );

  async function saveTheme(form: ThemeForm) {
    if (themeBusy || form.hidden) return;
    themeError = null;
    themeBusy = true;
    try {
      await setTicketTheme(form.pid, {
        theme_key: form.key || null,
        action: form.action.trim() || null,
        closed_on: form.key ? form.closedOn : null,
      });
      form.stored = form.key;
      if (!form.key) form.closedOn = null;
      await recurrence.reload();
    } catch (cause) {
      themeError = errorMessage(cause);
    } finally {
      themeBusy = false;
    }
  }

  function selectTicket(pid: string) {
    if (selectedPid === pid) return;
    selectedPid = pid;
    themeForm = null;
    themeError = null;
    cancelHandover();
  }

  // Open and pending tickets nothing has touched for a while (CRM-T317): tickets, never people.
  let stuckDays = $state(7);
  const stuck = resource(() => stuckTickets(stuckDays));
  const stuckColumns = $derived([
    { id: "title", header: t("common.name") },
    { id: "status", kind: "chip", header: t("common.status") },
    { id: "idle", kind: "number", header: t("ticket.idleDays") },
    { id: "touched", kind: "timestamp", header: t("ticket.lastTouched") },
  ]);
  const stuckRows = $derived(
    (stuck.value?.tickets ?? []).map((s) => ({
      id: s.pid,
      title: s.title,
      status: s.status,
      idle: s.idle_days,
      touched: s.last_touched_at,
    })),
  );

  const breachedTotal = $derived(breachedCount(tickets ?? []));
  const selected = $derived((tickets ?? []).find((x) => x.pid === selectedPid) ?? null);

  const columns = $derived([
    { id: "title", header: t("common.name") },
    { id: "priority", kind: "chip", header: t("ticket.priority") },
    { id: "status", kind: "chip", header: t("common.status") },
    { id: "channel", header: t("rpt.field.channel") },
    { id: "due", kind: "timestamp", header: t("ticket.due") },
    { id: "breach", kind: "flag", header: t("ticket.breached") },
  ]);

  let view = $state<SavedView | null>(null);
  const rows = $derived(
    applyFilter(tickets ?? [], view).map((x) => ({
      id: x.pid,
      title: x.title,
      priority: x.priority,
      status: x.status,
      channel: x.channel ?? "",
      due: x.first_response_due_at ?? "",
      breach: [
        slaBreached(x) ? t("ticket.breached") : x.paused_at ? t("ticket.paused") : "",
        x.wait_limit_exceeded_at ? t("ticket.waitExceeded") : "",
      ]
        .filter(Boolean)
        .join(" · "),
    })),
  );

  const shaped = $derived(applyShape(rows, columns, view));
  const headings = $derived(Object.fromEntries(columns.map((c) => [c.id, c.header])));

  async function replied(pid: string) {
    actionError = null;
    try {
      await ticketCustomerReply(pid);
      await list.reload();
    } catch (cause) {
      if (pid === selectedPid) actionError = errorMessage(cause);
    }
  }

  /** A blank assignee leaves the ticket unassigned (CRM-T317, CRM-T326). */
  async function handOver(draft: HandoverDraft) {
    if (draft.busy || !draft.reason.trim()) return;
    actionError = null;
    draft.busy = true;
    try {
      const nextTeam = draft.team.trim();
      await assignTicket(
        draft.pid,
        draft.to.trim() || null,
        draft.reason.trim(),
        nextTeam ? nextTeam : undefined,
      );
      if (handover === draft) handover = null;
      await Promise.all([list.reload(), selectedPid === draft.pid ? detail.reload() : undefined]);
    } catch (cause) {
      if (handover === draft) actionError = errorMessage(cause);
    } finally {
      draft.busy = false;
    }
  }

  async function move(pid: string, to: string) {
    actionError = null;
    try {
      await ticketStatus(pid, to);
      await list.reload();
    } catch (cause) {
      if (pid === selectedPid) actionError = errorMessage(cause);
    }
  }
</script>

<h1>{t("nav.tickets")}</h1>
<p><a class="button" href="/tickets/board">{t("common.board")}</a></p>
<ViewBar kind="ticket" bind:active={view} labels={headings} />

{#if error}
  <p class="error" data-testid="error">{t("common.error")}: {error}</p>
{:else if tickets === null}
  <p>{t("common.loading")}</p>
{:else}
  {#if breachedTotal > 0}
    <p><strong class="breach" data-testid="breached">{t("ticket.breached")}: {breachedTotal}</strong></p>
  {/if}
  <DataTable
    label={t("nav.tickets")}
    {view}
    columns={shaped.columns}
    rows={shaped.rows}
    onselect={selectTicket}
    testid="ticket-queue"
  />
  {#if selected}
    <div class="panel">
      <strong>{selected.title}</strong>
      {#each NEXT[selected.status] ?? [] as to (to)}
        <button onclick={() => void move(selected.pid, to)}>{arrow()} {to}</button>
      {/each}
      {#if selected.status === "pending"}
        <button onclick={() => void replied(selected.pid)} data-testid="ticket-replied">{t("ticket.replied")}</button>
      {/if}
      <p class="muted small" data-testid="ticket-reference">
        {t("ticket.reference")}: <code>[{ticketReference(selected.pid)}]</code>
      </p>
      <p class="small" data-testid="ticket-assignee">
        {t("ticket.assignee")}: {selected.assignee_ref ?? t("kanban.unassigned")}
        {#if selected.team}· {t("ticket.team")}: <code>{selected.team}</code>{/if}
      </p>
      {#if handover && handover.pid === selected.pid && selected.status !== "closed"}
        <form
          onsubmit={(event) => {
            event.preventDefault();
            if (handover) void handOver(handover);
          }}
          data-testid="ticket-handover-form"
        >
          <label>
            {t("ticket.handOverTo")}
            <input bind:value={handover.to} disabled={handover.busy} data-testid="ticket-handover-to" />
          </label>
          <label>
            {t("ticket.team")}
            <input bind:value={handover.team} disabled={handover.busy} data-testid="ticket-handover-team" />
          </label>
          <label>
            {t("ticket.handOverReason")}
            <input bind:value={handover.reason} required disabled={handover.busy} data-testid="ticket-handover-reason" />
          </label>
          <button type="submit" disabled={handover.busy || !handover.reason.trim()} data-testid="ticket-handover-confirm">
            {t("ticket.handOver")}
          </button>
          <button type="button" disabled={handover.busy} onclick={cancelHandover}>{t("deal.cancel")}</button>
        </form>
      {:else if selected.status !== "closed"}
        <button
          onclick={() => (handover = { pid: selected.pid, to: "", team: selected.team ?? "", reason: "", busy: false })}
          data-testid="ticket-handover"
        >
          {t("ticket.handOver")}
        </button>
      {/if}
      {#if detail.error}
        <p class="error" data-testid="ticket-detail-error">{t("common.error")}: {detail.error}</p>
      {/if}
      {#if themeForm?.pid === selected.pid && (themesList.value ?? []).length > 0 && selected.status !== "closed"}
        {const form = $derived(themeForm)}
        {#if form.hidden}
          <p class="small" data-testid="ticket-theme-masked">
            {t("ticket.themeAction")}: {t("common.masked")}
          </p>
        {:else}
          <form
            onsubmit={(event) => {
              event.preventDefault();
              void saveTheme(form);
            }}
            data-testid="ticket-theme-form"
          >
            <label>
              {t("ticket.themes")}
              <select
                bind:value={form.key}
                onchange={(event) => {
                  if (!event.currentTarget.value) form.action = "";
                }}
                disabled={themeBusy}
                data-testid="ticket-theme-select"
              >
                <option value="">{t("ticket.themeNoTheme")}</option>
                {#each (themesList.value ?? []).filter((th) => th.active || th.key === form.stored) as th (th.key)}
                  <option value={th.key}>{th.label}</option>
                {/each}
              </select>
            </label>
            <label>
              {t("ticket.themeAction")}
              <input bind:value={form.action} disabled={themeBusy} data-testid="ticket-theme-action" />
            </label>
            <button type="submit" disabled={themeBusy} data-testid="ticket-theme-save">
              {t("ticket.themeSet")}
            </button>
          </form>
          {#if themeError}
            <p class="error" data-testid="ticket-theme-error">{themeError}</p>
          {/if}
        {/if}
      {/if}
      {#if actionError}
        <p class="error" data-testid="action-error">{actionError}</p>
      {/if}
      {#if movements.length > 0}
        <h2>{t("ticket.history")}</h2>
        <ol data-testid="ticket-movements">
          {#each movements as m (m.created_at + (m.to_ref ?? ""))}
            <li>
              {m.from_ref ?? t("kanban.unassigned")} {arrow()} {m.to_ref ?? t("kanban.unassigned")}:
              {m.reason}
              <span class="muted small">{formatDateTime(m.created_at)}</span>
            </li>
          {/each}
        </ol>
      {/if}
      <LoadError error={suggestions.error} label={t("ticket.suggested")} testid="ticket-suggestions-error" />
      {#if suggested.length > 0}
        <h2>{t("ticket.suggested")}</h2>
        <ul data-testid="ticket-suggestions">
          {#each suggested as s (s.article_pid)}
            <li>
              <a href="/articles">{s.title}</a>
              <span class="muted">{s.matched.join(", ")}</span>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
{/if}

<h2>{t("ticket.stuck")}</h2>
<label>
  {t("ticket.stuckDays")}
  <input
    type="number"
    min="1"
    max="365"
    value={stuckDays}
    onchange={(event) => {
      const n = Number(event.currentTarget.value);
      if (Number.isInteger(n) && n >= 1 && n <= 365) stuckDays = n;
    }}
    data-testid="stuck-days"
  />
</label>
{#if stuck.error}
  <p class="error">{t("common.error")}: {stuck.error}</p>
{:else if stuck.value}
  <p class="muted small">
    {stuck.value.derivation}
    {#if stuck.value.as_of}· {t("rpt.asOf")}: {formatDateTime(stuck.value.as_of)}{/if}
  </p>
  <DataTable
    label={t("ticket.stuck")}
    columns={stuckColumns}
    rows={stuckRows}
    testid="stuck-tickets"
    empty={t("ticket.noneStuck")}
  />
{/if}

<h2>{t("ticket.themes")}</h2>
<LoadError error={themesList.error} testid="ticket-themes-list-error" />
{#if recurrence.error}
  <p class="error">{t("common.error")}: {recurrence.error}</p>
{:else if recurrence.value}
  <p class="muted small">
    {recurrence.value.derivation}
    {#if recurrence.value.total !== null}· {t("grid.total")}: {recurrence.value.total}{/if}
    {#if recurrence.value.no_theme !== null}· {t("ticket.themeNoTheme")}: {recurrence.value.no_theme}{/if}
    {#if recurrence.value.suppressed > 0}· {t("ticket.themeSuppressed")}: {recurrence.value.suppressed}{/if}
  </p>
  <DataTable
    label={t("ticket.themes")}
    columns={themeColumns}
    rows={themeRows}
    testid="ticket-themes-recurrence"
    empty={t("ticket.themeNoTheme")}
  />
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void saveNewTheme();
    }}
    data-testid="ticket-theme-manage-form"
  >
    <label>
      {t("ticket.themeManage")}
      <input bind:value={newThemeKey} placeholder="key" required disabled={newThemeBusy} />
    </label>
    <label>
      {t("common.name")}
      <input bind:value={newThemeLabel} required disabled={newThemeBusy} />
    </label>
    <button type="submit" disabled={newThemeBusy || !newThemeKey.trim() || !newThemeLabel.trim()}>
      {t("ticket.themeSet")}
    </button>
  </form>
  {#if newThemeError}
    <p class="error" data-testid="ticket-theme-manage-error">{newThemeError}</p>
  {/if}
  {#if (themesList.value ?? []).length > 0}
    <ul data-testid="ticket-themes-list">
      {#each themesList.value ?? [] as th (th.key)}
        <li>
          <code>{th.key}</code> — {th.label}
          · {t("wf.enabled")}: {th.active ? t("common.yes") : t("common.no")}
          <button
            type="button"
            disabled={newThemeBusy}
            onclick={() => void toggleThemeActive(th)}
            data-testid={`ticket-theme-toggle-${th.key}`}
          >
            {th.active ? t("common.no") : t("common.yes")}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
{/if}


<style>
  .breach {
    color: inherit;
  }
</style>
