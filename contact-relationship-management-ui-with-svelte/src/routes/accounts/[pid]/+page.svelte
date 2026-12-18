<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import { page } from "$app/state";
  import { editAccount, getAccount } from "#lib/api/crm.js";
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
  <ClvPanel {pid} />
  <Tags kind="accounts" {pid} />
  <CustomFields kind="accounts" {pid} />
  <Attachments kind="accounts" {pid} />
  <LinksPanel kind="accounts" {pid} />
{/if}
