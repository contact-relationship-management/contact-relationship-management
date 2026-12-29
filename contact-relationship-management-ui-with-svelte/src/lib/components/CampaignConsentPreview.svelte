<script lang="ts">
  import { campaignPreview } from "#lib/api/crm.js";
  import { t } from "#lib/i18n.svelte.js";
  import { formatDate, formatInteger } from "#lib/locale-format.js";
  import { resource } from "#lib/resource.svelte.js";
  import DataTable from "./DataTable.svelte";

  let { pid }: { pid: string } = $props();
  const result = resource(() => campaignPreview(pid));
  const preview = $derived(result.value);
  const columns = $derived([
    { id: "code", header: t("consent.jurisdiction") },
    { id: "count", kind: "number", header: t("campaign.recipients") },
    { id: "basis", header: t("campaign.basis") },
    { id: "regime", header: t("campaign.regime") },
    { id: "profile", header: t("campaign.profile") },
    { id: "status", header: t("common.status") },
    { id: "unacknowledged", header: t("campaign.unacknowledged") },
    { id: "missing", header: t("campaign.missingSender") },
  ]);
  const rows = $derived(
    (preview?.groups ?? []).map((group) => ({
      id: group.consent_jurisdiction ?? "default",
      code: group.consent_jurisdiction ?? "—",
      count: group.count,
      basis: group.basis,
      regime: group.regime,
      profile: group.profile_code
        ? `${group.profile_code} #${group.profile_seq}`
        : "—",
      status: group.profile_status ?? "—",
      unacknowledged: group.unacknowledged_regime ?? "—",
      missing:
        group.missing_sender_setting === "sender_name"
          ? t("org.senderName")
          : group.missing_sender_setting === "postal_address"
            ? t("org.postalAddress")
            : group.missing_sender_setting === "contact_link"
              ? t("org.contactLink")
              : (group.missing_sender_setting ?? "—"),
    })),
  );
</script>

{#if result.error}
  <p class="error" role="alert">{result.error}</p>
{:else if preview}
  <section
    data-testid="campaign-consent"
    aria-label={t("campaign.previewConsent")}
  >
    <p aria-live="polite">
      <strong>{t("campaign.recipients")} {formatInteger(preview.count)}</strong>
      ·
      {t("campaign.suppressed")}
      {formatInteger(preview.suppressed)} ·
      {t("campaign.purpose")} <bdi>{preview.purpose}</bdi> ·
      {t("rpt.asOf")}
      {formatDate(preview.as_of)} (<bdi>{preview.time_zone}</bdi>)
    </p>
    <p class="muted small">{t("campaign.previewScope")}</p>
    <DataTable
      label={t("campaign.previewConsent")}
      {columns}
      {rows}
      testid="campaign-consent-groups"
    />
  </section>
{:else}
  <p role="status">{t("common.loading")}</p>
{/if}
