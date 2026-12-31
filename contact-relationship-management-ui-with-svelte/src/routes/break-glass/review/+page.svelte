<script lang="ts">
  import { errorMessage, section, type Section } from "#lib/errors.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import DataTable from "#lib/components/DataTable.svelte";
  import {
    approveSupportGrant,
    exportSupportGrant,
    listBreakGlass,
    listSupportGrants,
    revokeSupportGrant,
    reviewBreakGlass,
  } from "#lib/api/crm.js";
  import type {
    BreakGlassGrant,
    SupportGrantExport,
    SupportGrantRecord,
  } from "#lib/api/crm.js";
  import { t } from "#lib/i18n.svelte.js";
  import { formatDateTime } from "#lib/locale-format.js";
  import { createIntents } from "#lib/intent.js";

  const MIN_NOTE = 10;

  let grants = $state<BreakGlassGrant[] | null>(null);
  let unreviewed = $state(0);
  let support = $state<Section<Awaited<ReturnType<typeof listSupportGrants>>> | null>(null);
  let selectedSupportPid = $state<string | null>(null);
  let exportedGrant = $state<SupportGrantExport | null>(null);
  let supportError = $state<string | null>(null);
  let error = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  let notes = $state<Record<string, string>>({});
  // One key per grant across retries of its review (CRM-T52).
  const intentFor = createIntents();

  let loadSeq = 0;

  async function load() {
    const seq = ++loadSeq;
    error = null;
    try {
      const [data, sup] = await Promise.all([
        listBreakGlass(),
        section(listSupportGrants()),
      ]);
      if (seq !== loadSeq) return;
      grants = data.grants;
      unreviewed = data.unreviewed;
      support = sup;
    } catch (cause) {
      if (seq === loadSeq) error = errorMessage(cause);
    }
  }

  $effect(() => {
    void load();
  });

  async function review(grant: BreakGlassGrant) {
    actionError = null;
    try {
      const note = (notes[grant.pid] ?? "").trim();
      const intent = intentFor(grant.pid);
      await reviewBreakGlass(grant.pid, note, intent.keyFor({ note }));
      intent.done();
      await load();
    } catch (cause) {
      actionError = errorMessage(cause);
    }
  }

  function when(value: string): string {
    return formatDateTime(value);
  }

  let selectedPid = $state<string | null>(null);
  const selected = $derived(
    (grants ?? []).find((g) => g.pid === selectedPid) ?? null,
  );
  const supportGrants = $derived<SupportGrantRecord[]>(support?.value?.grants ?? []);
  const selectedSupport = $derived(
    supportGrants.find((g) => g.pid === selectedSupportPid) ?? null,
  );

  const supportColumns = $derived([
    { id: "requester", header: t("breakGlass.subject") },
    { id: "ticket", header: t("col.ticket") },
    { id: "status", kind: "chip", header: t("common.status") },
    { id: "reason", header: t("breakGlass.reason") },
  ]);
  const supportRows = $derived(
    supportGrants.map((g) => ({
      id: g.pid,
      requester: g.requester,
      ticket: g.ticket_ref,
      status: g.status,
      reason: g.reason,
    })),
  );

  async function doApproveSupport(pid: string) {
    supportError = null;
    try {
      await approveSupportGrant(pid);
      await load();
    } catch (cause) {
      supportError = errorMessage(cause);
    }
  }

  async function doRevokeSupport(pid: string) {
    supportError = null;
    try {
      await revokeSupportGrant(pid);
      await load();
    } catch (cause) {
      supportError = errorMessage(cause);
    }
  }

  async function doExportSupport(pid: string) {
    supportError = null;
    try {
      exportedGrant = await exportSupportGrant(pid);
    } catch (cause) {
      supportError = errorMessage(cause);
    }
  }

  const columns = $derived([
    { id: "subject", header: t("breakGlass.subject") },
    { id: "when", header: t("breakGlass.requestedAt") },
    { id: "reason", header: t("breakGlass.reason") },
    { id: "review", header: t("common.actions") },
  ]);
  const rows = $derived(
    (grants ?? []).map((g) => ({
      id: g.pid,
      subject: g.subject,
      when: when(g.granted_at),
      reason: g.reason,
      review: g.reviewed_at
        ? `${t("breakGlass.reviewedBy")} ${g.reviewed_by}: ${g.review_note}`
        : "",
    })),
  );
</script>

<svelte:head><title>{t("breakGlass.reviewTitle")}</title></svelte:head>

<h1>{t("breakGlass.reviewTitle")}</h1>

{#if error}
  <p class="error" role="alert" data-testid="error">{t("common.error")}: {error}</p>
{:else if grants === null}
  <p>{t("common.loading")}</p>
{:else}
  <p data-testid="unreviewed">{t("breakGlass.unreviewed")}: <strong>{unreviewed}</strong></p>
  {#if actionError}
    <p class="error" role="alert" data-testid="action-error">{actionError}</p>
  {/if}
  <DataTable
    label={t("breakGlass.reviewTitle")}
    {columns}
    {rows}
    onselect={(pid) => (selectedPid = pid)}
    testid="grants"
  />
  {#if selected && !selected.reviewed_at}
    <div class="panel" data-testid="grant-review">
      <strong>{selected.subject}</strong>
      <label class="visually-hidden" for={`note-${selected.pid}`}>{t("breakGlass.note")}</label>
      <input
        id={`note-${selected.pid}`}
        placeholder={t("breakGlass.note")}
        bind:value={notes[selected.pid]}
      />
      <button
        type="button"
        disabled={(notes[selected.pid] ?? "").trim().length < MIN_NOTE}
        onclick={() => void review(selected)}
      >
        {t("breakGlass.recordReview")}
      </button>
    </div>
  {/if}

  <h2>{t("supportGrants.heading")}</h2>
  {#if supportError}
    <p class="error" role="alert" data-testid="support-grants-error">{supportError}</p>
  {/if}
  {#if support?.error}
    <LoadError error={support.error} testid="support-grants-load-error" />
  {:else if support?.refused}
    <p class="muted">{t("common.masked")}</p>
  {:else if support?.value}
    <p data-testid="support-grants-counts">
      {t("supportGrants.pending")}: <strong>{support.value.pending}</strong> ·
      {t("supportGrants.active")}: <strong>{support.value.active}</strong>
    </p>
    <DataTable
      label={t("supportGrants.heading")}
      columns={supportColumns}
      rows={supportRows}
      onselect={(pid) => {
        selectedSupportPid = pid;
        exportedGrant = null;
      }}
      testid="support-grants"
    />
  {/if}
  {#if selectedSupport}
    <div class="panel" data-testid="support-grant-actions">
      <strong>{selectedSupport.requester}</strong> ({selectedSupport.ticket_ref})
      {#if selectedSupport.status === "pending"}
        <button type="button" onclick={() => void doApproveSupport(selectedSupport.pid)}>
          {t("supportGrants.approve")}
        </button>
      {/if}
      {#if selectedSupport.status === "pending" || selectedSupport.status === "active"}
        <button type="button" onclick={() => void doRevokeSupport(selectedSupport.pid)}>
          {t("supportGrants.revoke")}
        </button>
      {/if}
      <button type="button" onclick={() => void doExportSupport(selectedSupport.pid)}>
        {t("supportGrants.export")}
      </button>
      {#if exportedGrant && exportedGrant.grant.pid === selectedSupport.pid}
        <p class="muted small" data-testid="support-grant-export-summary">
          {t("rpt.measure.count")}: {exportedGrant.audit_entries.length}
        </p>
      {/if}
    </div>
  {/if}
{/if}

<style>
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
