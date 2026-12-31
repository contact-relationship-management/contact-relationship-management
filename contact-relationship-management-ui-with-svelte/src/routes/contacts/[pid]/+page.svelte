<script lang="ts">
  import { onDestroy } from "svelte";
  import { errorMessage, unlessRefused } from "#lib/errors.js";
  import { resource } from "#lib/resource.svelte.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import DataTable from "#lib/components/DataTable.svelte";
  import Attachments from "#lib/components/Attachments.svelte";
  import CustomFields from "#lib/components/CustomFields.svelte";
  import RecordForm from "#lib/components/RecordForm.svelte";
  import Tags from "#lib/components/Tags.svelte";
  import LinksPanel from "#lib/components/LinksPanel.svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import {
    clearDuplicateDeferral,
    deferDuplicate,
    editContact,
    eraseContact,
    getContact,
    getContactDuplicates,
    getMarketingStop,
    getContactMerges,
    mergeContact,
    unmergeContact,
    recordConsent,
    liftMarketingStop,
    type Duplicate,
    type DuplicateField,
    type MergeEntry,
  } from "#lib/api/crm.js";
  import { money } from "#lib/money.js";
  import { i18n, t } from "#lib/i18n.svelte.js";
  import { formatDate, formatDateTime, formatPercent } from "#lib/locale-format.js";

  let actionError = $state<string | null>(null);
  let viewing = true;
  onDestroy(() => {
    viewing = false;
  });
  // The layout creates a fresh page instance when the contact changes.
  const pid = page.params.pid ?? "";

  // Editing the contact's own details (CRM-R38). An emptied optional box clears it.
  let editing = $state(false);
  let saved = $state(false);
  const CONTACT_FIELDS = [
    { key: "display_name", kind: "text", get label() { return t("common.name"); } },
    { key: "given_name", kind: "text", get label() { return t("contact.dupField.given_name"); } },
    { key: "family_name", kind: "text", get label() { return t("contact.dupField.family_name"); } },
    { key: "job_title", kind: "text", get label() { return t("contact.dupField.job_title"); } },
    {
      key: "consent_jurisdiction",
      kind: "text",
      get label() { return t("consent.jurisdiction"); },
      get hint() { return t("contact.jurisdictionHint"); },
      trim: false,
      attributes: { dir: "ltr", autocomplete: "off", autocapitalize: "characters", spellcheck: "false" },
    },
  ] as const;
  type ContactKey = (typeof CONTACT_FIELDS)[number]["key"];

  function startEdit() {
    saved = false;
    actionError = null;
    editing = true;
  }

  async function saveEdit({ display_name, ...optional }: Partial<Record<ContactKey, string>>) {
    const cleared = Object.fromEntries(
      Object.entries(optional).map(([key, value]) => [key, value || null]),
    );
    await editContact(pid, { ...(display_name === undefined ? {} : { display_name }), ...cleared });
    if (!viewing) return;
    editing = false;
    saved = true;
    await record.reload();
  }
  let erasing = $state(false);

  // Merging a duplicate into this contact (CRM-R24): a dry run first, so the
  // confirmation shows exactly what will move.
  let merging = $state<Duplicate | null>(null);
  let deferring = $state<Duplicate | null>(null);
  let deferReason = $state("");
  let deferUntil = $state("");
  let deferBusy = $state(false);
  let deferError = $state<string | null>(null);

  async function saveDeferral() {
    if (!deferring || deferBusy || !deferReason.trim()) return;
    deferError = null;
    deferBusy = true;
    try {
      await deferDuplicate(pid, {
        candidate_pid: deferring.contact.pid,
        reason: deferReason.trim(),
        deferred_until: deferUntil.trim() || null,
      });
      deferring = null;
      deferReason = "";
      deferUntil = "";
      await refreshDuplicates();
    } catch (cause) {
      deferError = errorMessage(cause);
    } finally {
      deferBusy = false;
    }
  }

  async function removeDeferral(candidatePid: string) {
    deferError = null;
    try {
      await clearDuplicateDeferral(pid, candidatePid);
      await refreshDuplicates();
    } catch (cause) {
      deferError = errorMessage(cause);
    }
  }
  const mergePreview = resource(async () =>
    merging ? mergeContact(merging.contact.pid, pid, "preview", true) : null,
  );
  const preview = $derived(mergePreview.value);
  let mergeReason = $state("");
  let mergeBusy = $state(false);
  let mergeError = $state<string | null>(null);
  let mergedName = $state<string | null>(null);

  // Undoing a merge (CRM-R26): a preview first, then a reason.
  let undoing = $state<MergeEntry | null>(null);
  const unmergePreview = resource(async () =>
    undoing ? unmergeContact(undoing.merged_pid, "preview", true) : null,
  );
  const undoPreview = $derived(unmergePreview.value);
  let undoReason = $state("");
  let undoBusy = $state(false);
  let undoError = $state<string | null>(null);
  let undoneName = $state<string | null>(null);

  // Bumped after a merge or an undo so the links panel reloads (CRM-R27).
  let linksVersion = $state(0);

  const record = resource(async () => (pid ? await getContact(pid) : null));
  const detail = $derived(record.value);
  const error = $derived(record.error);
  const likely = resource(() => getContactDuplicates(pid));
  const duplicateSearch = $derived(likely.value);
  function refreshDuplicates() {
    // A merge or undo can change which contacts are still candidates.
    likely.value = null;
    return likely.reload();
  }
  const mergeLog = resource(async () => {
    if (!pid) return [];
    return (await unlessRefused(getContactMerges(pid)))?.merges ?? [];
  });
  const merges = $derived<MergeEntry[]>(mergeLog.value ?? []);
  // Why the contact is sent no marketing whatever their consent (CRM-R20): a bounce, a complaint, or
  // a request kept through an earlier erasure. Only a person lifts it, never a new consent.
  const stopped = resource(() => getMarketingStop(pid));
  const STOP_REASONS = {
    bounce_hard: "contact.stopBounce",
    complaint: "contact.stopComplaint",
    do_not_contact: "contact.stopAsked",
  } as const;
  const stopReason = $derived(
    STOP_REASONS[(stopped.value?.reason ?? "") as keyof typeof STOP_REASONS],
  );
  let lifting = $state(false);
  let lifted = $state(false);
  let liftError = $state<string | null>(null);

  async function liftStop() {
    if (lifting || !confirm(t("contact.stopLiftConfirm"))) return;
    liftError = null;
    lifting = true;
    try {
      await liftMarketingStop(pid);
      if (!viewing) return;
      lifted = true;
      await stopped.reload();
    } catch (cause) {
      liftError = errorMessage(cause);
    } finally {
      lifting = false;
    }
  }

  const reloadAll = () =>
    Promise.all([
      record.reload(),
      refreshDuplicates(),
      mergeLog.reload(),
      stopped.reload(),
    ]);
  // Rough client-side gate from data already on the page — the
  // service is the authority (CRM-R20 also checks nurture
  // enrolments, which this page does not load); this only avoids
  // offering the button when it would obviously be refused.
  const hasOpenEngagement = $derived(
    (detail?.deals.some((deal) => deal.closed_at === null) ?? false) ||
      (detail?.tickets.some((ticket) => ticket.status === "open" || ticket.status === "pending") ??
        false),
  );

  function startUndo(entry: MergeEntry) {
    undoError = null;
    undoneName = null;
    undoReason = "";
    undoing = entry;
  }

  function cancelUndo() {
    undoing = null;
    undoReason = "";
    undoError = null;
  }

  async function confirmUndo() {
    if (!undoing || !undoPreview || undoBusy || !undoReason.trim()) return;
    undoBusy = true;
    undoError = null;
    try {
      await unmergeContact(undoing.merged_pid, undoReason.trim(), false);
      if (!viewing) return;
      undoneName = undoing.merged_name;
      cancelUndo();
      await reloadAll();
      linksVersion += 1;
    } catch (cause) {
      undoError = errorMessage(cause);
    } finally {
      undoBusy = false;
    }
  }



  // Rounded down, so a near-certain match never reads as "100%": only a
  // shared person record is certain.
  const percent = (d: Duplicate) =>
    formatPercent(d.deterministic ? 1 : Math.floor(d.probability * 100) / 100);
  const FIELD_LABELS = {
    given_name: "contact.dupField.given_name",
    family_name: "contact.dupField.family_name",
    email: "contact.dupField.email",
    phone: "contact.dupField.phone",
    organization: "contact.dupField.organization",
    job_title: "contact.dupField.job_title",
  } as const;
  const OUTCOME_LABELS = [
    ["agree", "contact.dupAgrees"],
    ["partial", "contact.dupPartial"],
    ["disagree", "contact.dupDiffers"],
    ["missing", "contact.dupUnavailable"],
  ] as const;
  const fieldNames = (d: Duplicate, outcome: DuplicateField["outcome"]) =>
    d.fields
      .filter((f) => f.outcome === outcome && Object.hasOwn(FIELD_LABELS, f.field))
      .map((f) => t(FIELD_LABELS[f.field as keyof typeof FIELD_LABELS]))
      .join(", ");

  const TABLE_LABELS = {
    activities: "contact.mergeTable.activities",
    leads: "contact.mergeTable.leads",
    deals: "contact.mergeTable.deals",
    tickets: "contact.mergeTable.tickets",
    email_deliveries: "contact.mergeTable.email_deliveries",
    consent_events: "contact.mergeTable.consent_events",
    nurture_enrollments: "contact.mergeTable.nurture_enrollments",
    working_group_members: "contact.mergeTable.working_group_members",
    external_links: "contact.mergeTable.external_links",
    email_suppressions: "contact.mergeTable.email_suppressions",
  } as const;
  // Everything the service counts is shown: a table with no name here shows its key (CRM-T547).
  const tableName = (key: string) =>
    Object.hasOwn(TABLE_LABELS, key)
      ? t(TABLE_LABELS[key as keyof typeof TABLE_LABELS])
      : key;
  const counted = (counts: Record<string, number>) =>
    Object.entries(counts)
      .filter(([, n]) => n > 0)
      .map(([key, n]) => `${tableName(key)}: ${n}`)
      .join(", ");

  function startMerge(d: Duplicate) {
    mergeError = null;
    mergedName = null;
    mergeReason = "";
    merging = d;
  }

  function cancelMerge() {
    merging = null;
    mergeReason = "";
    mergeError = null;
  }

  async function confirmMerge() {
    if (!merging || !preview || mergeBusy || !mergeReason.trim()) return;
    mergeBusy = true;
    mergeError = null;
    try {
      await mergeContact(merging.contact.pid, pid, mergeReason.trim(), false);
      if (!viewing) return;
      mergedName = merging.contact.display_name;
      cancelMerge();
      await reloadAll();
      linksVersion += 1;
    } catch (cause) {
      mergeError = errorMessage(cause);
    } finally {
      mergeBusy = false;
    }
  }

  async function consent(action: "granted" | "withdrawn") {
    actionError = null;
    try {
      await recordConsent(pid, action);
      if (viewing) await record.reload();
    } catch (cause) {
      actionError = errorMessage(cause);
    }
  }

  async function erase() {
    if (!confirm(t("contact.eraseConfirm"))) return;
    actionError = null;
    erasing = true;
    try {
      await eraseContact(pid);
      if (viewing) await goto("/contacts");
    } catch (cause) {
      actionError = errorMessage(cause);
    } finally {
      erasing = false;
    }
  }

  // Tables have headers now (the lists were headerless), from the catalogue (CRM-T175).
  const timelineColumns = $derived([
    { id: "when", header: t("col.when"), accessor: (r: Record<string, unknown>) => r.at, format: (_v: unknown, r: Record<string, unknown>) => String(r.when) },
    { id: "kind", kind: "chip", header: t("col.kind") },
    { id: "summary", header: t("col.summary") },
  ]);
  const timelineRows = $derived(
    (detail?.activities ?? []).map((a) => ({
      id: a.pid,
      at: a.occurred_at,
      when: formatDateTime(a.occurred_at),
      kind: a.kind,
      summary: a.summary,
    })),
  );
  const dealColumns = $derived([
    { id: "deal", header: t("col.deal") },
    { id: "amount", kind: "money", header: t("common.amount"), accessor: (r: Record<string, unknown>) => r.minor, format: (_v: unknown, r: Record<string, unknown>) => String(r.amount) },
    { id: "outcome", kind: "chip", header: t("col.outcome") },
  ]);
  const dealRows = $derived(
    (detail?.deals ?? []).map((d) => {
      const minor = d.amount_minor_text ?? d.amount_minor;
      return {
        id: d.pid,
        deal: d.name,
        minor: minor ?? "",
        amount: money(minor, d.currency, i18n.locale),
        outcome: d.closed_at ? (d.won ? t("deal.won") : t("deal.lost")) : "",
      };
    }),
  );
  const ticketColumns = $derived([
    { id: "ticket", header: t("col.ticket") },
    { id: "status", kind: "chip", header: t("common.status") },
  ]);
  const ticketRows = $derived(
    (detail?.tickets ?? []).map((x) => ({ id: x.pid, ticket: x.title, status: x.status })),
  );
</script>

{#if error}
  <p class="error" data-testid="error">{t("common.error")}: {error}</p>
{:else if detail === null}
  <p>{t("common.loading")}</p>
{:else if detail.contact.status === "erased"}
  <h1>{detail.contact.display_name}</h1>
{:else}
  <h1>{detail.contact.display_name}</h1>
  <div class="panel">
    <p>
      {detail.contact.job_title ?? ""} ·
      <span class="chip">{detail.contact.status}</span> ·
      {t("contact.consent")}:
      <strong data-testid="consent">{detail.contact.marketing_consent}</strong>
    </p>
    {#each detail.employments ?? [] as job (job.organization_ref)}
      <p data-testid="employment">
        <span class="chip">{t("contact.employee")}</span>
        {job.organization_ref} · {formatDate(job.since)}
      </p>
    {/each}
    {#if detail.contact.marketing_consent === "granted"}
      <button onclick={() => void consent("withdrawn")}>{t("contact.withdraw")}</button>
    {:else}
      <button onclick={() => void consent("granted")}>{t("contact.grant")}</button>
    {/if}
    {#if actionError}
      <p class="error" data-testid="action-error">{actionError}</p>
    {/if}
    {#if stopped.error}
      <p class="error" data-testid="stop-unknown">{t("contact.stopUnknown")}: {stopped.error}</p>
    {:else if stopped.value?.suppressed}
      <section data-testid="marketing-stop" aria-labelledby="stop-heading">
        <h2 id="stop-heading">{t("contact.stopTitle")}</h2>
        <p>
          {#if stopReason}{t(stopReason)}{/if}
          {#if stopped.value.since}
            {t("contact.stopSince")}: {formatDate(stopped.value.since)}.
          {/if}
        </p>
        <p class="muted">{t("contact.stopHint")}</p>
        <button onclick={() => void liftStop()} disabled={lifting} data-testid="stop-lift">
          {t("contact.stopLift")}
        </button>
        {#if liftError}<p class="error" role="alert" data-testid="stop-error">{liftError}</p>{/if}
      </section>
    {:else if lifted}
      <p role="status" data-testid="stop-lifted">{t("contact.stopLifted")}</p>
    {/if}
  </div>

  <div class="panel">
    {#if editing}
      <RecordForm
        name="contact"
        fields={CONTACT_FIELDS}
        values={{
          display_name: detail.contact.display_name,
          given_name: detail.contact.given_name ?? "",
          family_name: detail.contact.family_name ?? "",
          job_title: detail.contact.job_title ?? "",
          consent_jurisdiction: detail.contact.consent_jurisdiction ?? "",
        }}
        save={saveEdit}
        close={() => (editing = false)}
      />
    {:else}
      <p class="muted" data-testid="contact-names">
        {t("contact.dupField.given_name")}: {detail.contact.given_name ?? "—"} ·
        {t("contact.dupField.family_name")}: {detail.contact.family_name ?? "—"}
      </p>
      {#if detail.contact.consent_jurisdiction}
        <p data-testid="contact-jurisdiction">
          {t("consent.jurisdiction")} <bdi>{detail.contact.consent_jurisdiction}</bdi>
        </p>
      {/if}
      <button onclick={startEdit} data-testid="contact-edit">{t("contact.edit")}</button>
      {#if saved}<span data-testid="contact-saved">{t("contact.saved")}</span>{/if}
    {/if}
  </div>

  <div class="panel">
    <a
      href={`/api/proxy/contacts/${pid}/subject-access`}
      target="_blank"
      rel="noreferrer"
      data-testid="subject-access"
    >
      {t("contact.subjectAccess")}
    </a>
    {#if !hasOpenEngagement}
      <button onclick={() => void erase()} disabled={erasing} data-testid="erase">
        {t("contact.erase")}
      </button>
    {/if}
  </div>

  <h2>{t("contact.duplicates")}</h2>
  <p class="muted">{t("contact.duplicatesHint")}</p>
  {#if likely.error}
    <p class="error" role="alert" data-testid="duplicates-error">{likely.error}</p>
    <button onclick={() => void refreshDuplicates()}>{t("contact.retryDuplicates")}</button>
  {:else if duplicateSearch}
    {#if duplicateSearch.truncated}
      <p role="status">{t("contact.duplicatesPartial")}</p>
    {/if}
    {#if duplicateSearch.duplicates.length > 0}
      <ul data-testid="duplicates">
        {#each duplicateSearch.duplicates as d (d.contact.pid)}
          <li data-testid="duplicate">
            <a href={`/contacts/${d.contact.pid}`}>{d.contact.display_name}</a>
            {#if d.contact.job_title}· {d.contact.job_title}{/if}
            · <span class="chip"
              >{d.deterministic
                ? t("contact.dupCertain")
                : d.verdict === "match"
                  ? t("contact.dupMatch")
                  : t("contact.dupReview")}</span
            >
            · <span data-testid="duplicate-probability">{percent(d)}</span>
            {#if !d.deterministic}
              {#each OUTCOME_LABELS as [outcome, label] (outcome)}
                {const names = $derived(fieldNames(d, outcome))}
                {#if names}
                  <div class="muted small">{t(label)}: {names}.</div>
                {/if}
              {/each}
            {/if}
            {#if d.deferred}
              <p class="muted small" data-testid="duplicate-deferred">
                {t("contact.dupDeferred")}: {d.deferred.reason}
                {#if d.deferred.deferred_until}({formatDate(d.deferred.deferred_until)}){/if}
              </p>
            {/if}
            <div>
              <button
                onclick={() => startMerge(d)}
                disabled={merging !== null}
                data-testid="merge"
              >
                {t("contact.merge")}
              </button>
              {#if d.deferred}
                <button
                  type="button"
                  onclick={() => void removeDeferral(d.contact.pid)}
                  data-testid="duplicate-undefer"
                >
                  {t("contact.dupClearDefer")}
                </button>
              {:else}
                <button
                  type="button"
                  onclick={() => {
                    deferring = d;
                    deferReason = "";
                    deferUntil = "";
                    deferError = null;
                  }}
                  data-testid="duplicate-defer"
                >
                  {t("contact.dupDefer")}
                </button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else if !duplicateSearch.truncated}
      <p data-testid="duplicates-none">{t("contact.duplicatesNone")}</p>
    {/if}
    {#if deferring}
      <form
        class="panel"
        onsubmit={(event) => {
          event.preventDefault();
          void saveDeferral();
        }}
        data-testid="duplicate-defer-form"
      >
        <h3>{t("contact.dupDefer")}: {deferring.contact.display_name}</h3>
        <label>
          {t("ticket.handOverReason")}
          <input bind:value={deferReason} required disabled={deferBusy} data-testid="duplicate-defer-reason" />
        </label>
        <label>
          {t("contact.dupDeferUntil")}
          <input type="date" bind:value={deferUntil} disabled={deferBusy} data-testid="duplicate-defer-until" />
        </label>
        <button type="submit" disabled={deferBusy || !deferReason.trim()} data-testid="duplicate-defer-confirm">
          {t("contact.dupDefer")}
        </button>
        <button type="button" disabled={deferBusy} onclick={() => (deferring = null)}>
          {t("deal.cancel")}
        </button>
      </form>
    {/if}
    {#if deferError}
      <p class="error" data-testid="duplicate-defer-error">{deferError}</p>
    {/if}
  {:else}
    <p role="status" data-testid="duplicates-loading">{t("common.loading")}</p>
  {/if}
  {#if mergedName}
    <p role="status" data-testid="merge-done">{mergedName}: {t("contact.mergeDone")}</p>
  {/if}
  {#if merging}
    <section data-testid="merge-panel" aria-labelledby="merge-heading">
      <h3 id="merge-heading">{t("contact.merge")}: {merging.contact.display_name}</h3>
      {#if preview}
        <p data-testid="merge-moves">
          {t("contact.mergeMoves")}:
          {counted(preview.moved) || t("contact.mergeNothing")}.
        </p>
        {#if counted(preview.dropped)}
          <p data-testid="merge-drops">
            {t("contact.mergeDrops")}: {counted(preview.dropped)}.
          </p>
        {/if}
        <p data-testid="merge-consent">
          {t("contact.mergeConsent")}: <strong>{preview.consent.result}</strong>
        </p>
        <p class="muted">{t("contact.mergeWarn")}</p>
        <label>
          {t("contact.mergeReason")}
          <input bind:value={mergeReason} data-testid="merge-reason" />
        </label>
        <button
          onclick={() => void confirmMerge()}
          disabled={mergeBusy || !mergeReason.trim()}
          data-testid="merge-confirm"
        >
          {t("contact.mergeConfirm")}
        </button>
      {/if}
      <button onclick={cancelMerge} disabled={mergeBusy} data-testid="merge-cancel">{t("contact.mergeCancel")}</button>
      {#if mergeError || mergePreview.error}<p role="alert" data-testid="merge-error">{mergeError ?? mergePreview.error}</p>{/if}
    </section>
  {/if}

  {#if mergeLog.error}
    <h2>{t("contact.merges")}</h2>
    <LoadError error={mergeLog.error} testid="merges-error" />
  {/if}
  {#if merges.length > 0 || undoneName}
    <h2>{t("contact.merges")}</h2>
    <p class="muted">{t("contact.mergesHint")}</p>
    {#if merges.length > 0}
      <ul data-testid="merges">
        {#each merges as entry (entry.merged_pid)}
          <li data-testid="merged-entry">
            {entry.merged_name} · {t("contact.mergedOn")}
            {formatDate(entry.merged_at)}
            {#if entry.undoable}
              <button
                onclick={() => startUndo(entry)}
                disabled={undoing !== null}
                data-testid="unmerge"
              >
                {t("contact.unmerge")}
              </button>
            {:else}
              <span class="muted small">{t("contact.unmergeNot")}</span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if undoneName}
      <p role="status" data-testid="unmerge-done">{undoneName}: {t("contact.unmergeDone")}</p>
    {/if}
    {#if undoing}
      <section data-testid="unmerge-panel" aria-labelledby="unmerge-heading">
        <h3 id="unmerge-heading">{t("contact.unmerge")}: {undoing.merged_name}</h3>
        {#if undoPreview}
          <p data-testid="unmerge-restores">
            {t("contact.unmergeRestores")}:
            {counted(undoPreview.restored) || t("contact.mergeNothing")}.
          </p>
          {#if counted(undoPreview.left_behind)}
            <p data-testid="unmerge-left">
              {t("contact.unmergeLeft")}: {counted(undoPreview.left_behind)}.
            </p>
          {/if}
          {#if counted(undoPreview.dropped_restored)}
            <p data-testid="unmerge-drops">
              {t("contact.unmergeRestoredDrops")}: {counted(undoPreview.dropped_restored)}.
            </p>
          {/if}
          {#if undoPreview.fields_cleared.length > 0}
            <p data-testid="unmerge-cleared">
              {t("contact.unmergeCleared")}: {undoPreview.fields_cleared.join(", ")}.
            </p>
          {/if}
          <p data-testid="unmerge-consent">
            {t("contact.unmergeConsent")}: <strong>{undoPreview.consent.merged_result}</strong>
          </p>
          <p class="muted">{t("contact.unmergeWarn")}</p>
          <label>
            {t("contact.mergeReason")}
            <input bind:value={undoReason} data-testid="unmerge-reason" />
          </label>
          <button
            onclick={() => void confirmUndo()}
            disabled={undoBusy || !undoReason.trim()}
            data-testid="unmerge-confirm"
          >
            {t("contact.unmergeConfirm")}
          </button>
        {/if}
        <button onclick={cancelUndo} disabled={undoBusy} data-testid="unmerge-cancel">{t("contact.mergeCancel")}</button>
        {#if undoError || unmergePreview.error}<p role="alert" data-testid="unmerge-error">{undoError ?? unmergePreview.error}</p>{/if}
      </section>
    {/if}
  {/if}

  <Tags kind="contacts" {pid} />
  <CustomFields kind="contacts" {pid} />
  <Attachments kind="contacts" {pid} />
  <LinksPanel kind="contacts" {pid} version={linksVersion} />

  <h2>{t("contact.timeline")}</h2>
  {#if detail.truncated?.activities}
    <p class="muted" role="status" data-testid="activities-truncated">
      {t("contact.sectionTruncated")}
    </p>
  {/if}
  <DataTable
    label={t("contact.timeline")}
    columns={timelineColumns}
    rows={timelineRows}
    testid="timeline"
  />

  <h2>{t("nav.deals")}</h2>
  {#if detail.truncated?.deals}
    <p class="muted" role="status" data-testid="deals-truncated">
      {t("contact.sectionTruncated")}
    </p>
  {/if}
  <DataTable
    label={t("nav.deals")}
    columns={dealColumns}
    rows={dealRows}
    testid="contact-deals"
  />

  <h2>{t("nav.tickets")}</h2>
  {#if detail.truncated?.tickets}
    <p class="muted" role="status" data-testid="tickets-truncated">
      {t("contact.sectionTruncated")}
    </p>
  {/if}
  <DataTable
    label={t("nav.tickets")}
    columns={ticketColumns}
    rows={ticketRows}
    testid="contact-tickets"
  />
{/if}
