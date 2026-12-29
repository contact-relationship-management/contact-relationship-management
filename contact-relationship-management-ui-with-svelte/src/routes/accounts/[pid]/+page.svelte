<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import { page } from "$app/state";
  import {
    accountTeam,
    editAccount,
    getAccount,
    removeAccountTeamMember,
    upsertAccountTeamMember,
  } from "#lib/api/crm.js";
  import { errorMessage } from "#lib/errors.js";
  import { money } from "#lib/money.js";
  import ClvPanel from "#lib/components/ClvPanel.svelte";
  import Attachments from "#lib/components/Attachments.svelte";
  import CustomFields from "#lib/components/CustomFields.svelte";
  import RecordForm from "#lib/components/RecordForm.svelte";
  import Tags from "#lib/components/Tags.svelte";
  import LinksPanel from "#lib/components/LinksPanel.svelte";
  import { i18n, t } from "#lib/i18n.svelte.js";
  import { backArrow } from "#lib/locale-format.js";

  const pid = $derived(page.params.pid ?? "");
  const record = resource(() => getAccount(pid));
  const detail = $derived(record.value);
  const error = $derived(record.error);

  const team = resource(() => accountTeam(pid));
  let teamPersonRef = $state("");
  let teamRole = $state("");
  let teamBusy = $state(false);
  let teamError = $state<string | null>(null);

  async function addTeamMember() {
    if (teamBusy || !teamPersonRef.trim() || !teamRole.trim()) return;
    teamError = null;
    teamBusy = true;
    try {
      await upsertAccountTeamMember(pid, {
        person_ref: teamPersonRef.trim(),
        role: teamRole.trim(),
      });
      teamPersonRef = "";
      teamRole = "";
      await team.reload();
    } catch (cause) {
      teamError = errorMessage(cause);
    } finally {
      teamBusy = false;
    }
  }

  async function removeTeamMember(personRef: string) {
    teamError = null;
    try {
      await removeAccountTeamMember(pid, personRef);
      await team.reload();
    } catch (cause) {
      teamError = errorMessage(cause);
    }
  }

  // Editing the account's own details (CRM-R39). An emptied industry clears it.
  const TIERS = ["prospect", "customer", "partner", "former"];
  let editing = $state(false);
  let saved = $state(false);
  const ACCOUNT_FIELDS = [
    { key: "display_name", kind: "text", get label() { return t("common.name"); } },
    {
      key: "tier",
      kind: "choice",
      get label() { return t("account.tier"); },
      options: TIERS.map((tier) => ({ value: tier, label: tier })),
    },
    { key: "industry", kind: "text", get label() { return t("account.industry"); } },
  ] as const;
  type AccountKey = (typeof ACCOUNT_FIELDS)[number]["key"];

  function startEdit() {
    saved = false;
    editing = true;
  }

  async function saveEdit({ industry, ...rest }: Partial<Record<AccountKey, string>>) {
    await editAccount(pid, {
      ...rest,
      ...(industry === undefined ? {} : { industry: industry || null }),
    });
    editing = false;
    saved = true;
    await record.reload();
  }
</script>

<p><a href="/accounts"><span aria-hidden="true">{backArrow()}</span> {t("nav.accounts")}</a></p>
{#if error}
  <p class="error" data-testid="error">{t("common.error")}: {error}</p>
{:else if detail === null}
  <p>{t("common.loading")}</p>
{:else}
  <h1 data-testid="record-title">{detail.account.display_name}</h1>
  <p>
    <span class="chip">{detail.account.tier}</span>
    {#if detail.account.industry}<span class="muted">{detail.account.industry}</span>{/if}
  </p>
  {#if editing}
    <div class="panel">
      <RecordForm
        name="account"
        fields={ACCOUNT_FIELDS}
        values={{
          display_name: detail.account.display_name,
          tier: detail.account.tier,
          industry: detail.account.industry ?? "",
        }}
        save={saveEdit}
        close={() => (editing = false)}
      />
    </div>
  {:else}
    <button onclick={startEdit} data-testid="account-edit">{t("contact.edit")}</button>
    {#if saved}<span data-testid="account-saved">{t("contact.saved")}</span>{/if}
  {/if}
  {#if detail.contacts.length > 0}
    <h2>{t("nav.contacts")}</h2>
    <ul>
      {#each detail.contacts as contact (contact.pid)}
        <li><a href={`/contacts/${contact.pid}`}>{contact.display_name}</a></li>
      {/each}
    </ul>
  {/if}
  {#if detail.deals.length > 0}
    <h2>{t("nav.deals")}</h2>
    <ul>
      {#each detail.deals as deal (deal.pid)}
        <li>
          <a href={`/deals/${deal.pid}`}>{deal.name}</a>
          {money(deal.amount_minor_text ?? deal.amount_minor, deal.currency, i18n.locale)}
        </li>
      {/each}
    </ul>
  {/if}
  <h2>{t("account.team")}</h2>
  {#if team.error}
    <p class="error">{t("common.error")}: {team.error}</p>
  {:else if team.value}
    {#if team.value.length > 0}
      <ul data-testid="account-team-list">
        {#each team.value as member (member.person_ref)}
          <li>
            <code>{member.person_ref}</code> — <span class="chip">{member.role}</span>
            <button type="button" onclick={() => void removeTeamMember(member.person_ref)}>
              {t("contact.linkRemove")}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void addTeamMember();
      }}
      data-testid="account-team-form"
    >
      <label>
        {t("breakGlass.subject")}
        <input bind:value={teamPersonRef} placeholder="person:..." required disabled={teamBusy} />
      </label>
      <label>
        {t("col.role")}
        <input bind:value={teamRole} required disabled={teamBusy} />
      </label>
      <button type="submit" disabled={teamBusy || !teamPersonRef.trim() || !teamRole.trim()}>
        {t("account.teamAdd")}
      </button>
    </form>
    {#if teamError}
      <p class="error" data-testid="account-team-error">{teamError}</p>
    {/if}
  {/if}
  <ClvPanel {pid} />
  <Tags kind="accounts" {pid} />
  <CustomFields kind="accounts" {pid} />
  <Attachments kind="accounts" {pid} />
  <LinksPanel kind="accounts" {pid} />
{/if}
