<script lang="ts">
  import { resource } from "#lib/resource.svelte.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import Board from "#lib/components/Board.svelte";
  import type {
    KanbanCard,
    KanbanField,
    KanbanFieldEdit,
    KanbanLane,
  } from "@lilydesignsystem/svelte-kanban-board";
  import {
    editDeal,
    forecast,
    funnel,
    listDeals,
    listPipelines,
    moveDeal,
    placeCard,
  } from "#lib/api/crm.js";
  import {
    formMinorText,
    minorToInput,
    compareAmounts,
    money,
  } from "#lib/money.js";
  import { i18n, t, tf } from "#lib/i18n.svelte.js";
  import {
    formatDate,
    formatDateTime,
    formatDecimalText,
  } from "#lib/locale-format.js";
  import { boardLostReason, ratioFraction, ratioPercent, stageLabel } from "#lib/format.js";
  import type { ListedDeal, Stage } from "#lib/api/crm.js";
  import ViewBar from "#lib/components/ViewBar.svelte";
  import { applyFilter, applyShape } from "#lib/views.js";
  import type { SavedView } from "#lib/api/crm.js";

  /** A currency to show the forecast in too (CRM-R53); empty shows per-currency totals only. */
  let showIn = $state("");
  const projection = resource(() => {
    const to = showIn.trim().toUpperCase();
    return forecast(/^[A-Z]{3}$/.test(to) ? { convertTo: to } : {});
  });

  /** The pipeline the visitor picked; empty means the first. */
  let chosen = $state("");
  const board = resource(
    async () => {
      const want = chosen;
      const pipelines = await listPipelines();
      const active =
        pipelines.find((p) => p.pipeline.pid === want) ?? pipelines[0];
      const deals = active ? await listDeals(active.pipeline.pid) : [];
      const stageFunnel = active ? await funnel(active.pipeline.pid) : null;
      return { pipelines, active, deals, stageFunnel };
    },
    { keepWhileLoading: true },
  );
  const stages = $derived<Stage[]>(board.value?.active?.stages ?? []);
  const deals = $derived<ListedDeal[] | null>(board.value?.deals ?? null);
  async function refresh() {
    projection.value = null;
    await Promise.all([board.reload(), projection.reload()]);
  }
  const pipelines = $derived(board.value?.pipelines ?? []);
  const selectedPipeline = $derived(
    board.value?.active?.pipeline.pid ?? chosen,
  );
  const stageFunnel = $derived(board.value?.stageFunnel ?? null);
  const error = $derived(board.error);

  // Columns are the pipeline's stage rows — data, not a token table
  // (CRM-D3); terminal stages are drop targets that close the deal.
  const columns = $derived(
    stages.map((stage) => ({ id: stage.pid, title: stageLabel(stage) })),
  );

  const openDeals = $derived(
    (deals ?? []).filter((deal) => deal.closed_at === null),
  );
  const UNASSIGNED = "__unassigned";
  // KanbanBoard 0.9.2 checks that `card.values.amount` still equals the exact committed draft
  // before allowing Ctrl+Z / Ctrl+Y (`typed-fields.js` passes `{}` rather than `card.values`
  // to `field.parse`). Keep the last committed text while stored minor units and locale still
  // match; any external edit changes `minor` and falls back to `minorToInput`, preserving P80-T2.
  let committedAmounts = $state<
    Record<string, { minor: string; locale: string; text: string }>
  >({});

  const cards = $derived<KanbanCard[]>(
    openDeals.map((deal) => ({
      id: deal.pid,
      columnId: deal.stage_pid,
      laneId: deal.owner_ref ?? UNASSIGNED,
      title: deal.name,
      // The service's stalled flag (CRM-R4, CRM-D20), shown by the board as visible text.
      flag: deal.stalled ? t("deal.stalled") : undefined,
      values: {
        // The amount as the page's own number format types it, in the deal's own minor unit.
        amount: (() => {
          const minor = deal.amount_minor_text ?? deal.amount_minor;
          if (minor === null) return null;
          const last = committedAmounts[deal.pid];
          if (
            last &&
            last.minor === String(minor) &&
            last.locale === i18n.locale
          ) {
            return last.text;
          }
          return minorToInput(minor, deal.currency, i18n.locale);
        })(),
        close: deal.expected_close_on ?? null,
        currency: deal.currency,
      },
    })),
  );

  // Swimlanes: one per owner (a deal's `owner_ref`).
  const lanes = $derived<KanbanLane[]>(
    [...new Set(openDeals.map((d) => d.owner_ref ?? UNASSIGNED))]
      .sort()
      .map((id) => ({
        id,
        title: id === UNASSIGNED ? t("kanban.unassigned") : id,
      })),
  );

  // The amount shows with its own currency and edits as text in the page's own number format
  // ("1234,50" in German, "1500" yen), so a decimal comma is accepted (CRM-T167). A deal with no
  // currency shows a dash: none is assumed (CRM-T168).
  const minorOf = (value: unknown, currency: unknown) => {
    if (typeof value !== "string" || typeof currency !== "string" || !currency)
      return null;
    try {
      return formMinorText(value, currency, i18n.locale).minor;
    } catch {
      return null;
    }
  };
  const fields = $derived<KanbanField[]>([
    {
      id: "amount",
      header: t("kanban.amount"),
      type: "text",
      editable: true,
      format: (value: unknown, row: Record<string, unknown>) =>
        money(
          minorOf(value, row.currency),
          String(row.currency ?? ""),
          i18n.locale,
        ),
      validate: (value: unknown, values: Record<string, unknown>) =>
        minorOf(value, values.currency) === null
          ? t("money.amountInvalid")
          : undefined,
    },
    { id: "close", header: t("kanban.closeOn"), type: "date", editable: true },
  ]);

  async function onEdit(edit: KanbanFieldEdit) {
    const currency = openDeals.find(
      (deal) => deal.pid === edit.cardId,
    )?.currency;
    const minor =
      edit.fieldId === "amount" ? minorOf(edit.value, currency) : null;
    if (minor !== null) {
      await editDeal(edit.cardId, { amount_minor_text: minor });
      committedAmounts = {
        ...committedAmounts,
        [edit.cardId]: {
          minor,
          locale: i18n.locale,
          text: String(edit.value),
        },
      };
    } else if (edit.fieldId === "close" && typeof edit.value === "string") {
      await editDeal(edit.cardId, { expected_close_on: edit.value });
    }
    await refresh();
  }
  async function onRename(id: string, name: string) {
    await editDeal(id, { name });
    await refresh();
  }
  const onPosition = async (id: string, position: number) => {
    await placeCard("deals", id, position);
    await refresh();
  };

  // Drag between stage columns = the stage-move API (a lost target
  // carries a reason; the service enforces pipeline membership and
  // terminal immutability). The forecast strip re-reads the derived
  // number after every move — never client math. A refusal puts the card back.
  async function onMove(id: string, stagePid: string) {
    await moveDeal(id, stagePid, boardLostReason(stages, stagePid));
    await refresh();
  }

  // The plain list of deals can be viewed through a saved view (CRM-R35). A masked amount is
  // absent, so a view cannot be used to find out what it hides.
  let view = $state<SavedView | null>(null);
  const dealColumns = $derived([
    {
      id: "name",
      header: t("common.name"),
      href: (row: Record<string, unknown>) => `/deals/${row.id}`,
    },
    { id: "amount_minor", kind: "money", header: t("kanban.amount"),
      compare: compareAmounts,
      format: (value: unknown) => formatDecimalText(String(value), i18n.locale),
      exportValue: (row: Record<string, unknown>) => row.amount_minor,
    },
    { id: "currency", header: t("rpt.currency") },
    { id: "state", kind: "chip", header: t("common.status") },
    { id: "expected_close_on", kind: "date", header: t("kanban.closeOn") },
  ]);
  const dealRows = $derived(
    applyFilter(deals ?? [], view).map((deal) => {
      const minor = deal.amount_minor_text ?? deal.amount_minor;
      return {
        id: deal.pid,
        name: deal.name,
        // Keep canonical decimal text through sorting and export. Localize only the cell.
        amount_minor: minor === null ? "—" : minorToInput(String(minor), deal.currency, "en-US"),
        currency: deal.currency,
        state: deal.closed_at === null ? "open" : deal.won ? "won" : "lost",
        expected_close_on: deal.expected_close_on ?? "",
      };
    }),
  );
  const shaped = $derived(applyShape(dealRows, dealColumns, view));
  const headings = $derived(
    Object.fromEntries(dealColumns.map((c) => [c.id, c.header])),
  );

  const funnelColumns = $derived([
    { id: "stage", header: t("deal.stage") },
    { id: "entered", kind: "number", header: t("col.entered") },
    { id: "conversion", header: t("col.conversion") },
  ]);
  const funnelRows = $derived(
    (stageFunnel?.stages ?? []).map((row) => ({
      id: row.stage,
      stage: `${row.stage}${row.is_won ? " ✓" : row.is_lost ? " ✗" : ""}`,
      entered: row.entered,
      conversion: row.conversion_from_previous
        ? `${ratioPercent(row.conversion_from_previous)} (${ratioFraction(row.conversion_from_previous)})`
        : "—",
    })),
  );
</script>

<h1>{t("deal.board")}</h1>

<p>
  <label>
    <select
      aria-label={t("rpt.field.pipeline")}
      data-testid="pipeline-select"
      value={selectedPipeline}
      onchange={(event) => {
        chosen = event.currentTarget.value;
      }}
    >
      {#each pipelines as entry (entry.pipeline.pid)}
        <option value={entry.pipeline.pid}>{entry.pipeline.name}</option>
      {/each}
    </select>
  </label>
</p>

<p data-testid="forecast">
  {t("dash.forecast")}:
  {#if projection.error}
    <span class="error" role="alert">{t("common.error")}: {projection.error}</span>
  {:else if !projection.value}
    {t("common.loading")}
  {:else}
    {#if projection.value.totals_minor === null}
      {t("common.masked")}
    {:else}
      {#each Object.entries(projection.value.totals_minor) as [currency, minor] (currency)}
        <strong>{money(minor, currency, i18n.locale)}</strong>&nbsp;<wbr />
      {:else}
        <span class="muted">{t("dash.noData")}</span>
      {/each}
    {/if}
    {const forecastTime = $derived(projection.value.as_of)}
    {#if forecastTime}
      {t("rpt.asOf")} <time datetime={forecastTime}>{formatDateTime(forecastTime)}</time>
    {/if}
  {/if}
  <label>
    {t("rpt.convertTo")}
    <input
      bind:value={showIn}
      maxlength="3"
      size="4"
      data-testid="forecast-convert"
    />
  </label>
</p>
{#if projection.value?.totals_minor && projection.value.converted_minor != null}
  <p data-testid="forecast-converted">
    {t("dash.forecast")} ({projection.value.convert_to}):
    <strong
      >{money(
        projection.value.converted_minor,
        projection.value.convert_to!,
        i18n.locale,
      )}</strong
    >
    {#each projection.value.rates as used (used.from)}
      <span class="chip muted small">
        1 {used.from} = {formatDecimalText(used.rate)}
        {used.to}, {formatDate(used.effective_on)}, {used.source}
        {#if used.inverted}({t("rpt.inverted")}){/if}
      </span>
    {/each}
    {#each projection.value.unconverted as left (left.currency)}
      <span class="chip">
        {t("rpt.unconverted")}: {left.currency}
        {money(left.amount_minor, left.currency, i18n.locale)}
      </span>
    {/each}
  </p>
{/if}

{#if error}
  <p class="error" data-testid="error">{t("common.error")}: {error}</p>
{:else if deals === null}
  <p>{t("common.loading")}</p>
{:else}
  <Board
    label={t("deal.board")}
    {columns}
    {cards}
    {lanes}
    {fields}
    {onMove}
    {onPosition}
    canPosition={(id) => stages.some((stage) => stage.pid === id && !stage.is_won && !stage.is_lost)}
    {onEdit}
    {onRename}
    testid="deal-board"
  />
{/if}

{#if deals !== null && deals.length > 0}
  <h2>{t("nav.deals")}</h2>
  <ViewBar kind="deal" bind:active={view} labels={headings} />
  <DataTable
    label={t("nav.deals")}
    {view}
    columns={shaped.columns}
    rows={shaped.rows}
    testid="deal-list"
  />
{/if}

{#if stageFunnel}
  <h2>{tf("deal.funnelHeading", { name: stageFunnel.pipeline.name })}</h2>
  <p class="muted">
    {stageFunnel.derivation}
    {#if stageFunnel.as_of}· {t("rpt.asOf")}: {formatDateTime(stageFunnel.as_of)}{/if}
  </p>
  <DataTable
    label={t("deal.stageFunnel")}
    columns={funnelColumns}
    rows={funnelRows}
    testid="deal-funnel"
  />
{/if}
