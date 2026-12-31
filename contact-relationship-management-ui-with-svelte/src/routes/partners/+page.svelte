<!--
  Partners area (`/partners`): the declared-stakeholder register and
  power–interest grid (declared only — undeclared counted, never
  placed), the innovation-partnership register (forward-only
  lifecycle), and membership renewals + the lapsed list.
-->
<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import {
    createWorkingGroup,
    membershipsView,
    partnershipsRegister,
    stakeholdersView,
    upsertGroupMember,
    workingGroup,
    workingGroups,
    type GroupDetail,
    type WorkingGroup,
  } from "#lib/api/crm.js";
  import { errorMessage, section } from "#lib/errors.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import { t, tf, tn } from "#lib/i18n.svelte.js";
  import { arrow, formatDateTime } from "#lib/locale-format.js";

  type Stakeholders = Awaited<ReturnType<typeof stakeholdersView>>;
  type Partnerships = Awaited<ReturnType<typeof partnershipsRegister>>;
  type Memberships = Awaited<ReturnType<typeof membershipsView>>;

  const data = resource(async () => {
    const [stakeholders, partnerships, memberships, groups] = await Promise.all([
      stakeholdersView(),
      partnershipsRegister(),
      membershipsView(),
      section(workingGroups()),
    ]);
    return { stakeholders, partnerships, memberships, groups };
  });
  const stakeholders = $derived<Stakeholders | null>(data.value?.stakeholders ?? null);
  const partnerships = $derived<Partnerships | null>(data.value?.partnerships ?? null);
  const memberships = $derived<Memberships | null>(data.value?.memberships ?? null);
  const groups = $derived<WorkingGroup[]>(data.value?.groups.value ?? []);
  const error = $derived(data.error);

  let selectedGroupPid = $state<string | null>(null);
  const selectedGroup = resource<GroupDetail | null>(() =>
    selectedGroupPid ? workingGroup(selectedGroupPid) : Promise.resolve(null),
  );
  let newGroupName = $state("");
  let newGroupPurpose = $state("");
  let groupBusy = $state(false);
  let groupError = $state<string | null>(null);

  let memberContactPid = $state("");
  let memberRole = $state("");
  let memberJoinedOn = $state("");
  let memberLeftOn = $state("");
  let memberBusy = $state(false);
  let memberError = $state<string | null>(null);

  async function addGroup() {
    if (groupBusy || !newGroupName.trim()) return;
    groupError = null;
    groupBusy = true;
    try {
      await createWorkingGroup({
        name: newGroupName.trim(),
        purpose: newGroupPurpose.trim() || null,
      });
      newGroupName = "";
      newGroupPurpose = "";
      await data.reload();
    } catch (cause) {
      groupError = errorMessage(cause);
    } finally {
      groupBusy = false;
    }
  }

  async function saveGroupMember() {
    if (!selectedGroupPid || memberBusy || !memberContactPid.trim()) return;
    memberError = null;
    memberBusy = true;
    try {
      await upsertGroupMember(selectedGroupPid, {
        contact_pid: memberContactPid.trim(),
        role: memberRole.trim() || null,
        joined_on: memberJoinedOn.trim() || null,
        left_on: memberLeftOn.trim() || null,
      });
      memberContactPid = "";
      memberRole = "";
      memberJoinedOn = "";
      memberLeftOn = "";
      await selectedGroup.reload();
    } catch (cause) {
      memberError = errorMessage(cause);
    } finally {
      memberBusy = false;
    }
  }

  const groupColumns = $derived([
    { id: "name", header: t("common.name") },
    { id: "purpose", header: t("col.summary") },
  ]);
  const groupRows = $derived(
    groups.map((g) => ({
      id: g.pid,
      name: g.name,
      purpose: g.purpose ?? "",
    })),
  );
  const rosterColumns = $derived([
    { id: "name", header: t("common.name") },
    { id: "role", header: t("col.role") },
    { id: "joined_on", kind: "date", header: t("partner.joinedOn") },
    { id: "left_on", kind: "date", header: t("partner.leftOn") },
  ]);
  const rosterRows = $derived(
    (selectedGroup.value?.roster ?? []).map((m) => ({
      id: m.pid,
      name: m.display_name,
      role: m.role ?? "",
      joined_on: m.joined_on ?? "",
      left_on: m.left_on ?? "",
    })),
  );

  const SCALE = [1, 2, 3, 4, 5] as const;
  const cell = (p: number, i: number) => stakeholders?.grid[`p${p}i${i}`] ?? 0;

  const partnershipColumns = $derived([
    { id: "account", header: t("col.account") },
    { id: "kind", header: t("col.kind") },
    { id: "stage", header: t("deal.stage") },
    { id: "summary", header: t("col.summary") },
  ]);
  const partnershipRows = $derived(
    (partnerships?.register ?? []).map((row) => ({
      id: row.pid,
      account: row.account ?? row.account_pid,
      kind: row.kind,
      stage: row.stage,
      summary: row.summary,
    })),
  );
  const renewalColumns = $derived([
    { id: "account", header: t("col.account") },
    { id: "status", header: t("common.status") },
    { id: "renewal", kind: "date", header: t("col.renewal") },
  ]);
  const renewalRows = $derived(
    (memberships?.renewals_due ?? []).map((row) => ({
      id: row.pid,
      account: row.account ?? "",
      status: row.status,
      renewal: row.renewal_on ?? "",
    })),
  );
</script>

<svelte:head><title>{t("nav.partners")} — CRM</title></svelte:head>

<h1>{t("nav.partners")}</h1>
{#if error}<p class="error" data-testid="error">{error}</p>{/if}

{#if stakeholders}
  <h2>{t("partner.register")}</h2>
  <p class="muted">
    {stakeholders.note}
    {#if stakeholders.as_of}· {t("rpt.asOf")}: {formatDateTime(stakeholders.as_of)}{/if}
  </p>
  <div class="cols" data-testid="stakeholder-register">
    {#each Object.entries(stakeholders.by_role) as [role, rows] (role)}
      {#if rows.length > 0}
        <section>
          <h3>{role} ({rows.length})</h3>
          <ul>
            {#each rows as row (row.pid)}
              <li>
                {row.display_name}
                <span class="muted">
                  {tf("common.daysShort", { days: row.days_since_touch })} ·
                  {row.influence !== null && row.interest !== null
                    ? tf("partner.gridScore", { influence: row.influence, interest: row.interest })
                    : t("partner.noGridScores")}
                </span>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
    {/each}
  </div>
  <p class="muted">
    {tn("partner.undeclared", stakeholders.undeclared_contacts, {
      count: stakeholders.undeclared_contacts,
    })} ·
    {tn("partner.withoutScores", stakeholders.stakeholders_without_grid_scores, {
      count: stakeholders.stakeholders_without_grid_scores,
    })}
  </p>

  <h3>{t("partner.grid")}</h3>
  <table class="matrix" data-testid="stakeholder-grid">
    <thead>
      <tr><th>{tf("partner.gridAxes", { arrow: arrow() })}</th>{#each SCALE as interest (interest)}<th>{interest}</th>{/each}</tr>
    </thead>
    <tbody>
      {#each [...SCALE].reverse() as influence (influence)}
        <tr>
          <th>{influence}</th>
          {#each SCALE as interest (interest)}
            <td class={{ hot: influence >= 4 && interest >= 4 }}>{cell(influence, interest) || ""}</td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

{#if partnerships}
  <h2>{t("partner.partnerships")}</h2>
  <p class="muted">
    {#each Object.entries(partnerships.by_stage) as [stage, count] (stage)}
      {stage}: {count}&nbsp;
    {/each}
    {#if partnerships.as_of}· {t("rpt.asOf")}: {formatDateTime(partnerships.as_of)}{/if}
  </p>
  <DataTable
    label={t("partner.partnerships")}
    columns={partnershipColumns}
    rows={partnershipRows}
    testid="partnership-register"
    empty={t("partner.noPartnerships")}
  />
{/if}

{#if memberships}
  <h2>{t("partner.memberships")}</h2>
  <p class="muted">
    {tn("partner.recorded", memberships.memberships, {
      count: memberships.memberships,
      days: memberships.window_days,
    })}
    {#if memberships.as_of}· {t("rpt.asOf")}: {formatDateTime(memberships.as_of)}{/if}
  </p>
  <h3>{t("partner.renewalsDue")}</h3>
  <DataTable
    label={t("partner.renewalsDue")}
    columns={renewalColumns}
    rows={renewalRows}
    testid="membership-renewals"
    empty={t("partner.noRenewals")}
  />
  {#if memberships.lapsed.length > 0}
    <h3>{t("partner.lapsed")}</h3>
    <ul data-testid="membership-lapsed">
      {#each memberships.lapsed as row (row.pid)}
        <li>{row.account}</li>
      {/each}
    </ul>
  {/if}
{/if}

<h2>{t("partner.groups")}</h2>
{#if data.value?.groups.refused}
  <p class="muted">{t("common.masked")}</p>
{:else if data.value?.groups.error}
  <LoadError error={data.value.groups.error} testid="groups-error" />
{:else if data.value}
  <DataTable
    label={t("partner.groups")}
    columns={groupColumns}
    rows={groupRows}
    onselect={(pid) => {
      selectedGroupPid = pid;
      memberError = null;
    }}
    testid="working-groups"
    empty={t("partner.noGroups")}
  />
{/if}
<LoadError error={selectedGroup.error} testid="group-error" />
<form
  onsubmit={(event) => {
    event.preventDefault();
    void addGroup();
  }}
  data-testid="working-group-form"
>
  <label>
    {t("common.name")}
    <input bind:value={newGroupName} required disabled={groupBusy} />
  </label>
  <label>
    {t("col.summary")}
    <input bind:value={newGroupPurpose} disabled={groupBusy} />
  </label>
  <button type="submit" disabled={groupBusy || !newGroupName.trim()}>
    {t("partner.addGroup")}
  </button>
</form>
{#if groupError}
  <p class="error" data-testid="working-group-error">{groupError}</p>
{/if}

{#if selectedGroup.value}
  <div class="panel" data-testid="working-group-detail">
    <h3>{selectedGroup.value.group.name}</h3>
    {#if selectedGroup.value.group.purpose}
      <p class="muted">{selectedGroup.value.group.purpose}</p>
    {/if}
    <DataTable
      label={selectedGroup.value.group.name}
      columns={rosterColumns}
      rows={rosterRows}
      testid="working-group-roster"
    />
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void saveGroupMember();
      }}
      data-testid="working-group-member-form"
    >
      <label>
        {t("breakGlass.subject")}
        <input bind:value={memberContactPid} placeholder="contact pid" required disabled={memberBusy} />
      </label>
      <label>
        {t("col.role")}
        <input bind:value={memberRole} disabled={memberBusy} />
      </label>
      <label>
        {t("partner.joinedOn")}
        <input type="date" bind:value={memberJoinedOn} disabled={memberBusy} />
      </label>
      <label>
        {t("partner.leftOn")}
        <input type="date" bind:value={memberLeftOn} disabled={memberBusy} />
      </label>
      <button type="submit" disabled={memberBusy || !memberContactPid.trim()}>
        {t("account.teamAdd")}
      </button>
    </form>
    {#if memberError}
      <p class="error" data-testid="working-group-member-error">{memberError}</p>
    {/if}
  </div>
{/if}

<style>
  .cols { display: flex; gap: 2rem; flex-wrap: wrap; }
  .cols section { min-width: 12rem; }
  .cols ul { list-style: none; padding: 0; margin: 0; }
  .matrix td { text-align: center; min-width: 2.5rem; }
  .matrix td.hot { background: color-mix(in srgb, #b91c1c 25%, transparent); }
</style>
