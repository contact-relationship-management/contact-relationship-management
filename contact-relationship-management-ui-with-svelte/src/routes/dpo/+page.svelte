<!--
  DPO area (`/dpo`): consent coverage (each contact's current state
  counted verbatim), withdrawals in the window, consent events by
  source, and duplicate-contact hygiene (CRM-local rows sharing one
  person URN — the server's note states identity dedup stays
  upstream). Also the SLA register lives with support, not here.
-->
<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import {
    addConsentProfileRow,
    consentByAccount,
    consentProfiles,
    consentPurposes,
    dpo,
    upsertConsentJurisdiction,
    upsertConsentPurpose,
  } from "#lib/api/crm.js";
  import { t, tf } from "#lib/i18n.svelte.js";
  import { errorMessage, section } from "#lib/errors.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import { formatDateTime } from "#lib/locale-format.js";

  type DpoView = Awaited<ReturnType<typeof dpo>>;
  type ByAccount = Awaited<ReturnType<typeof consentByAccount>>;
  type ProfilesView = Awaited<ReturnType<typeof consentProfiles>>;
  type PurposeRow = Awaited<ReturnType<typeof consentPurposes>>[number];

  const data = resource(async () => {
    const [view, byAccount, profiles, purposes] = await Promise.all([
      dpo(),
      consentByAccount(),
      section(consentProfiles()),
      section(consentPurposes()),
    ]);
    return { view, byAccount, profiles, purposes };
  });
  const view = $derived<DpoView | null>(data.value?.view ?? null);
  const byAccount = $derived<ByAccount | null>(data.value?.byAccount ?? null);
  const profiles = $derived<ProfilesView | null>(data.value?.profiles.value ?? null);
  const purposes = $derived<PurposeRow[]>(data.value?.purposes.value ?? []);
  const error = $derived(data.error);

  let adminError = $state<string | null>(null);
  let saving = $state(false);

  // Jurisdiction form
  let jCode = $state("");
  let jLayer = $state("national");
  let jParent = $state("");

  // Append-only profile row form
  let rCode = $state("");
  let rKey = $state("consent.regime.email");
  let rValue = $state('"opt_in"');
  let rEffectiveFrom = $state("2026-01-01");
  let rSource = $state("");
  let rStatus = $state("example");

  // Consent purpose form
  let pKey = $state("");
  let pNameEn = $state("");
  let pActive = $state(true);
  let pSoftOptIn = $state(false);

  async function saveJurisdiction(event: SubmitEvent) {
    event.preventDefault();
    adminError = null;
    saving = true;
    try {
      await upsertConsentJurisdiction({
        code: jCode.trim(),
        layer: jLayer,
        parent: jParent.trim() || null,
      });
      jCode = "";
      jParent = "";
      data.reload();
    } catch (e) {
      adminError = errorMessage(e);
    } finally {
      saving = false;
    }
  }

  async function appendRow(event: SubmitEvent) {
    event.preventDefault();
    adminError = null;
    saving = true;
    try {
      await addConsentProfileRow({
        code: rCode.trim(),
        key: rKey,
        value: JSON.parse(rValue),
        effective_from: rEffectiveFrom,
        source: rSource.trim(),
        status: rStatus,
      });
      rSource = "";
      data.reload();
    } catch (e) {
      adminError = errorMessage(e);
    } finally {
      saving = false;
    }
  }

  async function savePurpose(event: SubmitEvent) {
    event.preventDefault();
    adminError = null;
    saving = true;
    try {
      await upsertConsentPurpose({
        key: pKey.trim(),
        names: { en: pNameEn.trim() },
        descriptions: {},
        active: pActive,
        soft_opt_in_eligible: pSoftOptIn,
      });
      pKey = "";
      pNameEn = "";
      data.reload();
    } catch (e) {
      adminError = errorMessage(e);
    } finally {
      saving = false;
    }
  }

  const jurisdictionColumns = $derived([
    { id: "code", header: t("dpo.colCode") },
    { id: "layer", header: t("col.kind") },
    { id: "parent", header: t("dpo.colParent") },
  ]);
  const jurisdictionRows = $derived(
    (profiles?.jurisdictions ?? []).map((j) => ({
      id: j.code,
      code: j.code,
      layer: j.layer,
      parent: j.parent ?? "—",
    })),
  );
  const profileRowColumns = $derived([
    { id: "code", header: t("dpo.colCode") },
    { id: "key", header: t("col.rule") },
    { id: "value", header: t("col.detail") },
    { id: "effective_from", header: t("col.when") },
    { id: "status", header: t("common.status") },
  ]);
  const profileRowItems = $derived(
    (profiles?.rows ?? []).map((r) => ({
      id: String(r.id),
      code: r.code,
      key: r.key,
      value: JSON.stringify(r.value),
      effective_from: r.effective_from,
      status: r.status,
    })),
  );
  const purposeColumns = $derived([
    { id: "key", header: t("dpo.colCode") },
    { id: "name", header: t("common.name") },
    { id: "active", header: t("dpo.colActive") },
    { id: "soft_opt_in", header: t("dpo.colSoftOptIn") },
  ]);
  const purposeRows = $derived(
    purposes.map((p) => ({
      id: p.key,
      key: p.key,
      name: p.names.en ?? p.key,
      active: p.active ? t("common.yes") : t("common.no"),
      soft_opt_in: p.soft_opt_in_eligible ? t("common.yes") : t("common.no"),
    })),
  );

  const sourceColumns = $derived([
    { id: "source", header: t("lead.source") },
    { id: "events", header: t("col.events") },
  ]);
  const sourceRows = $derived(
    Object.entries(view?.consent_events_by_source ?? {}).map(([source, count]) => ({
      id: source,
      source,
      events: count,
    })),
  );
  const accountColumns = $derived([
    { id: "account", header: t("col.account") },
    { id: "coverage", header: t("col.coverage") },
    {
      id: "withdrawals", kind: "number",
      header: tf("col.withdrawals", { days: byAccount?.window_days ?? "" }),
    },
  ]);
  const accountRows = $derived(
    (byAccount?.accounts ?? []).map((row) => ({
      id: row.pid,
      account: row.display_name,
      coverage:
        Object.entries(row.consent_coverage)
          .map(([state, count]) => `${state}: ${count}`)
          .join("  ") || t("dpo.noContacts"),
      withdrawals: row.withdrawals_in_window,
    })),
  );
  const duplicateColumns = $derived([
    { id: "person", header: t("col.personUrn") },
    { id: "contacts", header: t("nav.contacts") },
  ]);
  const duplicateRows = $derived(
    (view?.duplicate_person_refs ?? []).map((group) => ({
      id: group.person_ref,
      person: group.person_ref,
      contacts: group.contacts.map((c) => c.display_name).join("  "),
    })),
  );
</script>

<svelte:head><title>{t("nav.dpo")} — CRM</title></svelte:head>

<h1>{t("nav.dpo")}</h1>
{#if error}<p class="error" data-testid="error">{error}</p>{/if}

{#if view}
  <p class="muted">
    {view.note}
    {#if view.as_of}· {t("rpt.asOf")}: {formatDateTime(view.as_of)}{/if}
  </p>
  <section class="tiles" data-testid="dpo-tiles">
    <div class="tile"><strong>{view.contacts}</strong><span>{t("dpo.contacts")}</span></div>
    {#each Object.entries(view.consent_coverage) as [state, count] (state)}
      <div class="tile"><strong>{count}</strong><span>{tf("dpo.consentState", { state })}</span></div>
    {/each}
    <div class="tile">
      <strong>{view.withdrawals_in_window}</strong>
      <span>{tf("dpo.withdrawals", { days: view.window_days })}</span>
    </div>
  </section>

  <h2>{t("dpo.bySource")}</h2>
  <DataTable
    label={t("dpo.bySource")}
    columns={sourceColumns}
    rows={sourceRows}
    testid="dpo-sources"
    empty={t("dpo.noEvents")}
  />

  <h2>{t("dpo.byAccount")}</h2>
  {#if byAccount}
    <DataTable
      label={t("dpo.byAccount")}
      columns={accountColumns}
      rows={accountRows}
      testid="dpo-by-account"
      empty={t("dpo.noAccounts")}
    />
  {/if}

  <h2>{t("dpo.duplicates")}</h2>
  <DataTable
    label={t("dpo.duplicates")}
    columns={duplicateColumns}
    rows={duplicateRows}
    testid="dpo-duplicates"
    empty={t("dpo.noDuplicates")}
  />

  {#if adminError}<p class="error" data-testid="dpo-admin-error">{adminError}</p>{/if}

  {#if data.value?.profiles.error}
    <h2>{t("dpo.profiles")}</h2>
    <LoadError error={data.value.profiles.error} testid="dpo-profiles-error" />
  {/if}
  {#if profiles}
    <h2>{t("dpo.profiles")}</h2>
    <DataTable
      label={t("dpo.profiles")}
      columns={jurisdictionColumns}
      rows={jurisdictionRows}
      testid="dpo-jurisdictions"
      empty={t("dpo.noProfiles")}
    />
    <form class="inline-form" onsubmit={saveJurisdiction} data-testid="jurisdiction-form">
      <label>
        Code
        <input type="text" bind:value={jCode} placeholder="XA" required />
      </label>
      <label>
        Layer
        <select bind:value={jLayer}>
          <option value="supranational">supranational</option>
          <option value="national">national</option>
          <option value="subnational">subnational</option>
        </select>
      </label>
      <label>
        Parent
        <input type="text" bind:value={jParent} placeholder="XB" />
      </label>
      <button type="submit" disabled={saving}>{t("dpo.addJurisdiction")}</button>
    </form>

    <h3>{t("dpo.profileRows")}</h3>
    <DataTable
      label={t("dpo.profileRows")}
      columns={profileRowColumns}
      rows={profileRowItems}
      testid="dpo-profile-rows"
      empty={t("dpo.noProfileRows")}
    />
    <form class="inline-form" onsubmit={appendRow} data-testid="profile-row-form">
      <label>
        Code
        <input type="text" bind:value={rCode} placeholder="XA" required />
      </label>
      <label>
        Key
        <select bind:value={rKey}>
          {#each profiles.registry as param (param.key)}
            <option value={param.key}>{param.key}</option>
          {/each}
        </select>
      </label>
      <label>
        JSON value
        <input type="text" bind:value={rValue} required />
      </label>
      <label>
        Effective from
        <input type="date" bind:value={rEffectiveFrom} required />
      </label>
      <label>
        Status
        <select bind:value={rStatus}>
          <option value="example">example</option>
          <option value="read">read</option>
        </select>
      </label>
      <label>
        Source
        <input type="text" bind:value={rSource} placeholder="source" required />
      </label>
      <button type="submit" disabled={saving}>{t("dpo.addProfileRow")}</button>
    </form>
  {/if}

  <h2>{t("dpo.purposes")}</h2>
  {#if data.value?.purposes.error}
    <LoadError error={data.value.purposes.error} testid="dpo-purposes-error" />
  {:else if data.value?.purposes.refused}
    <p class="muted">{t("common.masked")}</p>
  {:else if data.value}
    <DataTable
      label={t("dpo.purposes")}
      columns={purposeColumns}
      rows={purposeRows}
      testid="dpo-purposes"
      empty={t("dpo.noPurposes")}
    />
  {/if}
  {#if profiles}
    <form class="inline-form" onsubmit={savePurpose} data-testid="purpose-form">
      <label>
        Key
        <input type="text" bind:value={pKey} placeholder="partner_updates" required />
      </label>
      <label>
        Name (en)
        <input type="text" bind:value={pNameEn} placeholder="Partner updates" required />
      </label>
      <label>
        <input type="checkbox" bind:checked={pActive} />
        Active
      </label>
      <label>
        <input type="checkbox" bind:checked={pSoftOptIn} />
        Soft opt-in eligible
      </label>
      <button type="submit" disabled={saving}>{t("dpo.savePurpose")}</button>
    </form>
  {/if}
{/if}
