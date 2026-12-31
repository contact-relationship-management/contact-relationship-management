<script lang="ts">
  import { PageError, errorMessage } from "#lib/errors.js";
  import { resource } from "#lib/resource.svelte.js";
  import CampaignTimeline from "#lib/components/CampaignTimeline.svelte";
  import CampaignConsentPreview from "#lib/components/CampaignConsentPreview.svelte";
  import DataTable from "#lib/components/DataTable.svelte";
  import {
    campaignFunnel,
    campaignStatus,
    createCampaign,
    listCampaigns,
    listSegments,
    listTemplates,
    runCampaign,
    setUnknownOutcome,
    PURPOSES,
  } from "#lib/api/crm.js";
  import { currencyCode, money } from "#lib/money.js";
  import { ratioPercent } from "#lib/format.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import { i18n, t, tf } from "#lib/i18n.svelte.js";
  import { arrow, formatDate, formatDecimalText, formatInteger } from "#lib/locale-format.js";
  import type {
    Campaign,
    Purpose,
    Ratio,
    ReportRateUsed,
    ReportUnconverted,
    UnknownOutcome,
  } from "#lib/api/crm.js";
  import type { StringKey } from "#lib/i18n.svelte.js";

  const list = resource(listCampaigns);
  const campaigns = $derived(list.value);
  const error = $derived(list.error);
  let funnel = $state<{
    pid: string;
    leads: number;
    won_revenue_minor: number | null;
    roi: Ratio | null;
    rate_date: string | null;
    rate_day_zone: string | null;
    rates: ReportRateUsed[];
    unconverted: ReportUnconverted[];
  } | null>(null);
  let convert = $state(false);
  let closeDay = $state(false);
  let actionError = $state<string | null>(null);
  let previewRequest = $state(0);

  async function run(campaign: Campaign) {
    previewRequest = 0;
    actionError = null;
    try {
      if (campaign.status === "draft") {
        await campaignStatus(campaign.pid, "scheduled");
      }
      await runCampaign(campaign.pid);
    } catch (cause) {
      actionError = errorMessage(cause);
    }
    // Also after a refusal: the campaign may have been scheduled before its run was refused.
    await list.reload();
  }

  async function cancel(campaign: Campaign) {
    if (!confirm(t("campaign.cancelConfirm"))) return;
    actionError = null;
    try {
      await campaignStatus(campaign.pid, "cancelled");
    } catch (cause) {
      actionError = errorMessage(cause);
    }
    await list.reload();
  }

  // Only the latest request may write, so a slow answer cannot replace a later one.
  let funnelSeq = 0;
  async function showFunnel(campaign: Campaign) {
    const seq = ++funnelSeq;
    actionError = null;
    let data: Awaited<ReturnType<typeof campaignFunnel>>;
    try {
      data = await campaignFunnel(campaign.pid, {
        convert,
        rateBasis: convert && closeDay ? "close_day" : undefined,
      });
    } catch (cause) {
      if (seq !== funnelSeq) return;
      funnel = null;
      actionError = errorMessage(cause);
      return;
    }
    if (seq !== funnelSeq) return;
    funnel = {
      pid: campaign.pid,
      leads: data.leads,
      won_revenue_minor: data.won_revenue_minor,
      roi: data.roi,
      rate_date: data.rate_date,
      rate_day_zone: data.rate_day_zone ?? null,
      rates: data.rates,
      unconverted: data.unconverted,
    };
  }

  function roiLabel(roi: Ratio | null): string {
    return ratioPercent(roi);
  }

  const segments = resource(listSegments);
  const templates = resource(listTemplates);
  let creating = $state(false);
  let name = $state("");
  let segmentPid = $state("");
  let templatePid = $state("");
  let subject = $state("");
  let body = $state("");
  // The currency its cost and ROI are in: required, never assumed (CRM-T168).
  let currency = $state("");
  let purpose = $state<Purpose>("marketing");
  let jurisdiction = $state("");
  // At most once unless the campaign must reach the person (CRM-T380).
  let unknownOutcome = $state<UnknownOutcome>("do_not_resend");
  const purposeLabel: Record<Purpose, StringKey> = {
    marketing: "purpose.marketing",
    newsletter: "purpose.newsletter",
    events: "purpose.events",
    product_updates: "purpose.product_updates",
  };
  const RULES: { value: UnknownOutcome; label: StringKey }[] = [
    { value: "resend", label: "campaign.resend" },
    { value: "do_not_resend", label: "campaign.doNotResend" },
  ];
  // The rule chosen for the selected campaign, before it is saved.
  let ruleDraft = $state<UnknownOutcome | null>(null);
  let ruleSaved = $state(false);

  async function saveRule(campaign: Campaign, rule: UnknownOutcome) {
    actionError = null;
    ruleSaved = false;
    try {
      await setUnknownOutcome(campaign.pid, rule);
      await list.reload();
      ruleSaved = true;
    } catch (cause) {
      actionError = errorMessage(cause);
    }
  }

  async function create() {
    actionError = null;
    try {
      const code = currencyCode(currency);
      if (code === null) throw new PageError(t("money.currencyRequired"));
      await createCampaign({
        name,
        currency: code,
        purpose,
        ...(jurisdiction ? { consent_jurisdiction: jurisdiction } : {}),
        unknown_outcome: unknownOutcome,
        ...(segmentPid ? { segment_pid: segmentPid } : {}),
        ...(templatePid
          ? { template_pid: templatePid }
          : { subject: subject || undefined, body: body || undefined }),
      });
      creating = false;
      name = segmentPid = templatePid = subject = body = currency = "";
      purpose = "marketing";
      jurisdiction = "";
      unknownOutcome = "do_not_resend";
      await list.reload();
    } catch (cause) {
      actionError = errorMessage(cause);
    }
  }

  let selectedPid = $state<string | null>(null);
  const selected = $derived(
    (campaigns ?? []).find((c) => c.pid === selectedPid) ?? null,
  );

  const columns = $derived([
    { id: "name", header: t("common.name") },
    { id: "status", kind: "chip", header: t("common.status") },
    { id: "recipients", header: t("campaign.recipients") },
  ]);
  const rows = $derived(
    (campaigns ?? []).map((c) => ({
      id: c.pid,
      name: c.name,
      status: c.status,
      recipients: [c.recipients, c.delivered, c.opened, c.clicked]
        .map((n) => formatInteger(n))
        .join(` ${arrow()} `),
    })),
  );
</script>

<h1>{t("nav.campaigns")}</h1>
<p>
  <button type="button" data-testid="campaign-new" onclick={() => (creating = !creating)}>
    {t("campaign.new")}
  </button>
  <a class="button" href="/templates">{t("tpl.title")}</a>
</p>
{#if creating}
  <LoadError error={segments.error} label={t("campaign.segment")} testid="campaign-segments-error" />
  <LoadError error={templates.error} label={t("campaign.template")} testid="campaign-templates-error" />
  <form
    class="panel"
    data-testid="campaign-form"
    onsubmit={(event) => {
      event.preventDefault();
      void create();
    }}
  >
    <label>{t("common.name")} <input data-testid="campaign-name" bind:value={name} required /></label>
    <label>
      {t("campaign.currency")}
      <input data-testid="campaign-currency" bind:value={currency} required maxlength="3" size="4" />
    </label>
    <label>
      {t("campaign.segment")}
      <select data-testid="campaign-segment" bind:value={segmentPid}>
        <option value="">{t("campaign.noSegment")}</option>
        {#each segments.value ?? [] as segment (segment.pid)}
          <option value={segment.pid}>{segment.name}</option>
        {/each}
      </select>
    </label>
    <label>
      {t("campaign.template")}
      <select data-testid="campaign-template" bind:value={templatePid}>
        <option value="">{t("campaign.ownMessage")}</option>
        {#each templates.value ?? [] as template (template.pid)}
          <option value={template.pid}>{template.name}</option>
        {/each}
      </select>
    </label>
    <label>
      {t("campaign.purpose")}
      <select data-testid="campaign-purpose" bind:value={purpose}>
        {#each PURPOSES as option (option)}
          <option value={option}>{t(purposeLabel[option])}</option>
        {/each}
      </select>
    </label>
    <label>
      {t("consent.jurisdiction")}
      <input
        data-testid="campaign-jurisdiction"
        bind:value={jurisdiction}
        aria-describedby="campaign-jurisdiction-hint"
        dir="ltr"
        autocomplete="off"
        autocapitalize="characters"
        spellcheck="false"
        size="8"
      />
    </label>
    <p class="muted small" id="campaign-jurisdiction-hint">{t("campaign.jurisdictionHint")}</p>
    <fieldset data-testid="campaign-unknown-outcome" aria-describedby="unknown-outcome-hint">
      <legend>{t("campaign.unknownOutcome")}</legend>
      <p class="muted small" id="unknown-outcome-hint">{t("campaign.unknownOutcomeHint")}</p>
      {#each RULES as rule (rule.value)}
        <label>
          <input
            type="radio"
            name="unknown-outcome"
            value={rule.value}
            bind:group={unknownOutcome}
            data-testid={`campaign-rule-${rule.value}`}
          />
          {t(rule.label)}
        </label>
      {/each}
    </fieldset>
    {#if !templatePid}
      <label>{t("tpl.subject")} <input data-testid="campaign-subject" bind:value={subject} /></label>
      <label>
        {t("tpl.body")}
        <textarea data-testid="campaign-body" rows="5" bind:value={body}></textarea>
      </label>
    {/if}
    <button type="submit" data-testid="campaign-create">{t("campaign.create")}</button>
  </form>
{/if}

{#if error}
  <p class="error" data-testid="error">{t("common.error")}: {error}</p>
{:else if campaigns === null}
  <p>{t("common.loading")}</p>
{:else}
  {#if actionError}
    <p class="error" data-testid="action-error">{actionError}</p>
  {/if}
  <DataTable
    label={t("nav.campaigns")}
    {columns}
    {rows}
    onselect={(pid) => {
      selectedPid = pid;
      previewRequest = 0;
      funnelSeq += 1;
      funnel = null;
      ruleDraft = null;
      ruleSaved = false;
    }}
    testid="campaigns"
  />
  {#if selected}
    <div class="panel" data-testid="campaign-actions">
      <strong>{selected.name}</strong>
      {#if selected.consent_jurisdiction}
        <span>{t("consent.jurisdiction")} <bdi>{selected.consent_jurisdiction}</bdi></span>
      {/if}
      {#if selected.segment_pid && ["draft", "scheduled"].includes(selected.status)}
        <button data-testid="campaign-preview" onclick={() => previewRequest++}>
          {t("campaign.previewConsent")}
        </button>
      {/if}
      <!-- A running campaign can be run on, where an earlier run stopped part-way. -->
      {#if ["draft", "scheduled", "running"].includes(selected.status)}
        <button onclick={() => void run(selected)}>{t("campaign.run")}</button>
        <button onclick={() => void cancel(selected)} data-testid="campaign-cancel">
          {t("campaign.cancel")}
        </button>
      {/if}
      <button onclick={() => void showFunnel(selected)}>{t("campaign.funnel")}</button>
      {#if previewRequest && selected.segment_pid && ["draft", "scheduled"].includes(selected.status)}
        {#key previewRequest}
          <CampaignConsentPreview pid={selected.pid} />
        {/key}
      {/if}
      {#if selected.unknown_outcome && selected.status !== "completed" && selected.status !== "cancelled"}
        <form
          class="inline"
          data-testid="campaign-rule-form"
          onsubmit={(event) => {
            event.preventDefault();
            void saveRule(selected, ruleDraft ?? selected.unknown_outcome!);
          }}
        >
          <label>
            {t("campaign.unknownOutcome")}
            <select
              data-testid="campaign-rule"
              value={ruleDraft ?? selected.unknown_outcome}
              onchange={(event) => {
                ruleDraft = event.currentTarget.value as UnknownOutcome;
                ruleSaved = false;
              }}
              aria-describedby="unknown-outcome-rule-hint"
            >
              {#each RULES as rule (rule.value)}
                <option value={rule.value}>{t(rule.label)}</option>
              {/each}
            </select>
          </label>
          <button type="submit" data-testid="campaign-rule-save">{t("campaign.saveRule")}</button>
          {#if ruleSaved}<span role="status" data-testid="campaign-rule-saved">{t("campaign.ruleSaved")}</span>{/if}
          <span class="muted small" id="unknown-outcome-rule-hint">{t("campaign.unknownOutcomeHint")}</span>
        </form>
      {:else if selected.unknown_outcome}
        <span class="muted small" data-testid="campaign-rule-fixed">
          {t("campaign.unknownOutcome")}:
          {t(RULES.find((r) => r.value === selected.unknown_outcome)!.label)}
        </span>
      {/if}
      <label>
        <input
          type="checkbox"
          bind:checked={convert}
          onchange={() => void showFunnel(selected)}
          data-testid="funnel-convert"
        />
        {t("campaign.convert")}
      </label>
      <label>
        <input
          type="checkbox"
          bind:checked={closeDay}
          disabled={!convert}
          onchange={() => void showFunnel(selected)}
          data-testid="funnel-close-day"
        />
        {t("clv.closeDay")}
      </label>
      {#if funnel?.pid === selected.pid}
        <p data-testid="funnel">
          {t("nav.leads")}: {funnel.leads} ·
          {money(funnel.won_revenue_minor, selected.currency, i18n.locale)} ·
          {t("campaign.roi")}: <strong>{roiLabel(funnel.roi)}</strong>
          {#if funnel.roi}
            <span class="muted">
              ({funnel.roi.numerator} / {funnel.roi.denominator})
            </span>
          {/if}
        </p>
        {#if funnel.rate_day_zone}
          <p class="muted small" data-testid="funnel-zone">
            {tf("days.countedIn", { zone: funnel.rate_day_zone })}
          </p>
        {/if}
        {#if funnel.rates.length > 0}
          <p class="muted small" data-testid="funnel-rates">
            {t("rpt.ratesUsed")}{funnel.rate_date ? ` (${formatDate(funnel.rate_date)})` : ""}:
            {#each funnel.rates as used ([used.from, used.effective_on, used.inverted].join("|"))}
              <span class="chip">
                1 {used.from} = {formatDecimalText(used.rate)}
                {used.to}, {formatDate(used.effective_on)}, {used.source}
                {#if used.inverted}({t("rpt.inverted")}){/if}
              </span>
            {/each}
          </p>
        {/if}
        {#if funnel.unconverted.length > 0}
          <p data-testid="funnel-unconverted">
            {t("rpt.unconverted")}:
            {#each funnel.unconverted as left (left.currency)}
              <span class="chip">
                {left.currency}: {money(left.amount_minor, left.currency, i18n.locale)}
              </span>
            {/each}
            <span class="muted small">{t("rpt.unconvertedHint")}</span>
          </p>
        {/if}
      {/if}
    </div>
  {/if}
  <CampaignTimeline campaigns={campaigns ?? []} />
{/if}
