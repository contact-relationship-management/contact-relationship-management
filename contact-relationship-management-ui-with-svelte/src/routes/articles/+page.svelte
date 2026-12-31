<script lang="ts">
  import { errorMessage, unlessRefused } from "#lib/errors.js";
  import { resource } from "#lib/resource.svelte.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import { articleStatus, articleVersions, kbDeflection, listArticles } from "#lib/api/crm.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import { t, tf } from "#lib/i18n.svelte.js";
  import { formatDate, formatPercent } from "#lib/locale-format.js";
  import type { Article } from "#lib/api/crm.js";

  let query = $state("");
  // The search runs when the box is committed, not on every keystroke.
  let applied = $state("");
  let actionError = $state<string | null>(null);
  const list = resource(() => listArticles(applied || undefined));
  const articles = $derived(list.value);
  const error = $derived(list.error);

  async function publish(article: Article) {
    actionError = null;
    try {
      await articleStatus(article.pid, "published");
      await list.reload();
    } catch (cause) {
      actionError = errorMessage(cause);
    }
  }

  // What the public help centre has done lately (CRM-R57); a reader without the right gets nothing.
  const deflection = resource(() => unlessRefused(kbDeflection(30)));
  const stats = $derived(deflection.value);
  const percent = (r: { value: number | null }) =>
    formatPercent(r.value);

  let selectedPid = $state<string | null>(null);
  const selected = $derived(
    (articles ?? []).find((a) => a.pid === selectedPid) ?? null,
  );

  // The published text later edits replaced, read-only (CRM-T313); a first version has none.
  const history = resource(() =>
    selected && selected.version > 1
      ? articleVersions(selected.pid)
      : Promise.resolve([]),
  );
  const earlier = $derived(history.value ?? []);

  const columns = $derived([
    { id: "title", header: t("common.name") },
    { id: "status", kind: "chip", header: t("common.status") },
    {
      id: "version",
      kind: "number",
      header: t("article.version"),
      format: (v: unknown) => `v${v}`,
    },
  ]);
  const rows = $derived(
    (articles ?? []).map((a) => ({
      id: a.pid,
      title: a.title,
      status: a.status,
      version: a.version,
    })),
  );
</script>

<h1>{t("nav.articles")}</h1>

<div class="panel">
  <label>
    {t("article.search")}
    <input bind:value={query} onchange={() => (applied = query)} />
  </label>
</div>

<LoadError error={deflection.error} label={t("kb.title")} testid="kb-deflection-error" />
{#if stats}
  <div class="panel" data-testid="kb-deflection">
    <strong>{t("kb.title")}</strong>
    <span class="muted small">({stats.days} {t("kb.days")})</span>
    <ul>
      <li>{t("kb.views")}: {stats.views}</li>
      <li>
        {t("kb.searches")}: {stats.searches}
        ({t("kb.noResult")}: {stats.searches_without_result})
      </li>
      <li>{t("kb.helped")}: {stats.helpful_yes} · {t("kb.notHelped")}: {stats.helpful_no}</li>
      <li>{t("kb.tickets")}: {stats.tickets_opened}</li>
      <li>
        {t("kb.deflection")}: <strong>{percent(stats.deflection)}</strong>
        <span class="muted small">
          ({stats.deflection.numerator} / {stats.deflection.denominator})
        </span>
      </li>
    </ul>
    {#if stats.time_zone}
      <p class="muted small" data-testid="deflection-zone">
        {tf("days.countedIn", { zone: stats.time_zone })}
      </p>
    {/if}
    <p class="muted small">{stats.note}</p>
  </div>
{/if}

{#if error}
  <p class="error" data-testid="error">{t("common.error")}: {error}</p>
{:else if articles === null}
  <p>{t("common.loading")}</p>
{:else}
  <DataTable
    label={t("nav.articles")}
    {columns}
    {rows}
    onselect={(pid) => (selectedPid = pid)}
    testid="articles"
  />
  {#if selected}
    <div class="panel" data-testid="article-actions">
      <strong>{selected.title}</strong>
      <span class="chip">{selected.status}</span>
      {#if selected.status === "draft"}
        <button onclick={() => void publish(selected)}>{t("article.publish")}</button>
      {/if}
      {#if actionError}
        <p class="error" role="alert" data-testid="action-error">{actionError}</p>
      {/if}
      <LoadError error={history.error} label={t("article.earlier")} testid="article-versions-error" />
      {#if earlier.length > 0}
        <h2>{t("article.earlier")}</h2>
        <ol data-testid="article-versions">
          {#each earlier as v (v.version)}
            <li>
              <details>
                <summary>
                  v{v.version} · {v.title}
                  <span class="muted small">{tf("article.replacedOn", { date: formatDate(v.replaced_at) })}</span>
                </summary>
                <p>{v.body}</p>
              </details>
            </li>
          {/each}
        </ol>
      {/if}
    </div>
  {/if}
{/if}
