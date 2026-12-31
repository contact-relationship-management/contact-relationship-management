<!--
  Engagement area (`/engagement`): relationship-cadence aging
  (untouched contacts/accounts, no-next-touch coverage), the
  engagement workload (kinds + recorded sentiment — unrecorded stays
  unrecorded), and member-account health with the silent list. All
  server-derived; derivations shown verbatim.
-->
<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import LoadError from "#lib/components/LoadError.svelte";
  import {
    cadence,
    contactLoad,
    createEngagementExercise,
    engagementExercises,
    engagementWorkload,
    membersHealth,
  } from "#lib/api/crm.js";
  import { errorMessage, section } from "#lib/errors.js";
  import { t, tf, tn } from "#lib/i18n.svelte.js";
  import { formatDate, formatDateTime } from "#lib/locale-format.js";

  type Cadence = Awaited<ReturnType<typeof cadence>>;
  type Workload = Awaited<ReturnType<typeof engagementWorkload>>;
  type Members = Awaited<ReturnType<typeof membersHealth>>;
  type LoadView = Awaited<ReturnType<typeof contactLoad>>;
  type ExerciseRow = Awaited<ReturnType<typeof engagementExercises>>[number];

  const data = resource(async () => {
    const [aging, workload, members, load, exercises] = await Promise.all([
      cadence(),
      engagementWorkload(),
      membersHealth(),
      section(contactLoad()),
      section(engagementExercises()),
    ]);
    return { aging, workload, members, load, exercises };
  });
  const aging = $derived<Cadence | null>(data.value?.aging ?? null);
  const workload = $derived<Workload | null>(data.value?.workload ?? null);
  const members = $derived<Members | null>(data.value?.members ?? null);
  const load = $derived<LoadView | null>(data.value?.load.value ?? null);
  const exercises = $derived<ExerciseRow[]>(data.value?.exercises.value ?? []);
  const error = $derived(data.error);

  let exTitle = $state("");
  let exPurpose = $state("events");
  let exStatus = $state("planned");
  let exError = $state<string | null>(null);
  let exSaving = $state(false);

  async function addExercise(event: SubmitEvent) {
    event.preventDefault();
    exError = null;
    exSaving = true;
    try {
      await createEngagementExercise({
        title: exTitle.trim(),
        purpose: exPurpose.trim(),
        status: exStatus,
      });
      exTitle = "";
      data.reload();
    } catch (e) {
      exError = errorMessage(e);
    } finally {
      exSaving = false;
    }
  }

  const loadColumns = $derived([
    { id: "contact", header: t("col.contact") },
    { id: "touches", kind: "number", header: t("attr.touches") },
    { id: "over", kind: "chip", header: t("engage.overThreshold") },
  ]);
  const loadRows = $derived(
    (load?.contacts ?? []).map((row) => ({
      id: row.pid,
      contact: row.display_name,
      touches: row.total_touches,
      over: row.over_threshold ? t("common.yes") : t("common.no"),
    })),
  );
  const exerciseColumns = $derived([
    { id: "title", header: t("common.name") },
    { id: "purpose", header: t("engage.purpose") },
    { id: "status", header: t("common.status") },
  ]);
  const exerciseRows = $derived(
    exercises.map((row) => ({
      id: row.pid,
      title: row.title,
      purpose: row.purpose,
      status: row.status,
    })),
  );

  const contactColumns = $derived([
    { id: "contact", header: t("col.contact") },
    { id: "role", header: t("col.role") },
    { id: "days", kind: "number", header: t("col.daysSinceTouch") },
    { id: "next", header: t("col.nextTouch") },
  ]);
  const contactRows = $derived(
    (aging?.untouched_contacts ?? []).map((row) => ({
      id: row.pid,
      contact: row.display_name,
      role: row.stakeholder_role ?? "—",
      days: row.days_since_touch,
      next: row.has_next_touch ? t("common.yes") : t("common.no"),
    })),
  );
  const accountColumns = $derived([
    { id: "account", header: t("col.account") },
    { id: "role", header: t("col.role") },
    { id: "days", kind: "number", header: t("col.daysSinceTouch") },
  ]);
  const accountRows = $derived(
    (aging?.untouched_accounts ?? []).map((row) => ({
      id: row.pid,
      account: row.display_name,
      role: row.stakeholder_role ?? "—",
      days: row.days_since_touch,
    })),
  );
  const kindColumns = $derived([
    { id: "kind", header: t("col.kind") },
    { id: "touches", kind: "number", total: "sum", header: t("attr.touches") },
  ]);
  const kindRows = $derived(
    Object.entries(workload?.per_kind ?? {}).map(([kind, count]) => ({
      id: kind,
      kind,
      touches: count,
    })),
  );
  const sentimentColumns = $derived([
    { id: "sentiment", header: t("col.sentiment") },
    { id: "touches", kind: "number", total: "sum", header: t("attr.touches") },
  ]);
  const sentimentRows = $derived(
    Object.entries(workload?.sentiment ?? {}).map(([key, count]) => ({
      id: key,
      sentiment: key,
      touches: count,
    })),
  );
  const memberColumns = $derived([
    { id: "account", header: t("col.account") },
    { id: "membership", header: t("col.membership") },
    { id: "contacts", kind: "number", total: "sum", header: t("nav.contacts") },
    { id: "days", kind: "number", header: t("col.daysSinceTouch") },
    { id: "followups", kind: "number", total: "sum", header: t("col.openFollowups") },
    { id: "tickets", kind: "number", total: "sum", header: t("col.openTickets") },
    { id: "silent", kind: "chip", header: t("col.silent") },
  ]);
  const memberRows = $derived(
    (members?.accounts ?? []).map((row) => ({
      id: row.pid,
      account: row.display_name,
      membership: row.membership
        ? tf("engage.since", {
            status: row.membership.status,
            date: formatDate(row.membership.joined_on),
          })
        : "—",
      contacts: row.contacts,
      days: row.days_since_touch,
      followups: row.open_followups,
      tickets: row.open_tickets,
      silent: row.silent ? t("common.yes") : t("common.no"),
    })),
  );
</script>

<svelte:head><title>{t("nav.engagement")} — CRM</title></svelte:head>

<h1>{t("nav.engagement")}</h1>
{#if error}<p class="error" data-testid="error">{error}</p>{/if}

{#if aging}
  <h2>{t("engage.cadence")}</h2>
  <p class="muted">
    {aging.derivation} · {tf("engage.threshold", { days: aging.threshold_days })}
    {#if aging.as_of}· {t("rpt.asOf")}: {formatDateTime(aging.as_of)}{/if}
  </p>
  <p data-testid="cadence-coverage">
    {tn("engage.noNextTouch", aging.contacts_without_next_touch, {
      count: aging.contacts_without_next_touch,
    })}
  </p>
  <h3>{t("engage.untouchedContacts")}</h3>
  <DataTable
    label={t("engage.untouchedContacts")}
    columns={contactColumns}
    rows={contactRows}
    testid="cadence-contacts"
    empty={t("engage.everyoneTouched")}
  />
  <h3>{t("engage.untouchedAccounts")}</h3>
  <DataTable
    label={t("engage.untouchedAccounts")}
    columns={accountColumns}
    rows={accountRows}
    testid="cadence-accounts"
    empty={t("engage.everyAccountTouched")}
  />
{/if}

{#if workload}
  <h2>{tf("engage.workload", { days: workload.window_days })}</h2>
  <p class="muted">
    {workload.note}
    {#if workload.as_of}· {t("rpt.asOf")}: {formatDateTime(workload.as_of)}{/if}
  </p>
  <p data-testid="workload-touches">
    {tn("engage.touches", workload.touches, { count: workload.touches })}
  </p>
  <div class="cols">
    <DataTable
      label={t("engage.byKind")}
      columns={kindColumns}
      rows={kindRows}
      testid="workload-kinds"
    />
    <DataTable
      label={t("engage.bySentiment")}
      columns={sentimentColumns}
      rows={sentimentRows}
      testid="workload-sentiment"
    />
  </div>
{/if}

{#if members}
  <h2>{t("engage.memberHealth")}</h2>
  <p class="muted">
    {members.derivation} ·
    {tn("engage.silent", members.silent_accounts, {
      count: members.silent_accounts,
      days: members.threshold_days,
    })}
    {#if members.as_of}· {t("rpt.asOf")}: {formatDateTime(members.as_of)}{/if}
  </p>
  <DataTable
    label={t("engage.memberHealth")}
    columns={memberColumns}
    rows={memberRows}
    testid="member-health"
    empty={t("engage.noAccounts")}
  />
{/if}

{#if data.value?.load.error}
  <h2>{t("engage.contactLoad")}</h2>
  <LoadError error={data.value.load.error} testid="contact-load-error" />
{:else if load}
  <h2>{t("engage.contactLoad")}</h2>
  <p class="muted">
    {load.derivation}
    {#if load.as_of}· {t("rpt.asOf")}: {formatDateTime(load.as_of)}{/if}
  </p>
  <DataTable
    label={t("engage.contactLoad")}
    columns={loadColumns}
    rows={loadRows}
    testid="contact-load"
    empty={t("engage.noContactLoad")}
  />
{/if}

<h2>{t("engage.exercises")}</h2>
{#if exError}<p class="error" data-testid="exercise-error">{exError}</p>{/if}
{#if data.value?.exercises.refused}
  <p class="muted">{t("common.masked")}</p>
{:else if data.value?.exercises.error}
  <LoadError error={data.value.exercises.error} testid="exercises-error" />
{:else if data.value}
  <DataTable
    label={t("engage.exercises")}
    columns={exerciseColumns}
    rows={exerciseRows}
    testid="engagement-exercises"
    empty={t("engage.noExercises")}
  />
{/if}
<form class="inline-form" onsubmit={addExercise} data-testid="exercise-form">
  <label>
    {t("common.name")}
    <input type="text" bind:value={exTitle} required />
  </label>
  <label>
    {t("engage.purpose")}
    <input type="text" bind:value={exPurpose} required />
  </label>
  <label>
    {t("common.status")}
    <select bind:value={exStatus}>
      <option value="planned">planned</option>
      <option value="open">open</option>
      <option value="closed">closed</option>
    </select>
  </label>
  <button type="submit" disabled={exSaving}>{t("engage.addExercise")}</button>
</form>

<style>
  .cols { display: flex; gap: 2rem; flex-wrap: wrap; }
</style>
