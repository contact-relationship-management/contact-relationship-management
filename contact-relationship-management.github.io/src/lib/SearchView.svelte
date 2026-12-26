<script lang="ts">
  import { page } from "$app/state";
  import { href } from "#lib/href.js";
  import { t } from "#lib/i18n.js";
  import { indexLocalesForQuery, search, type Entry } from "#lib/search.js";
  import { isRtl, langTag } from "#lib/site.js";

  let { locale = null }: { locale?: string | null } = $props();

  // The query is the bare query string the header's SearchPicker writes (`/search/?consent`). It is read in an
  // effect, not during rendering: a prerendered page has no query string, and SvelteKit refuses to read one.
  let query = $state("");
  let loadedKey = $state("");
  let entries = $state<Entry[] | null>(null);
  let failed = $state(false);

  $effect(() => {
    try {
      query = decodeURIComponent(page.url.search.slice(1));
    } catch {
      query = page.url.search.slice(1);
    }
  });

  // Fetch only the English docs index plus the relevant per-locale index(es) on demand.
  $effect(() => {
    if (!query) return;
    const extraLocales = indexLocalesForQuery(locale, query);
    const key = `${locale ?? "root"}:${extraLocales.join(",")}`;
    if (key === loadedKey && (entries || failed)) return;
    loadedKey = key;
    entries = null;
    failed = false;

    const urls = [href("/search-index.json"), ...extraLocales.map((code) => href(`/${code}/search-index.json`))];
    Promise.all(
      urls.map((url) =>
        fetch(url).then((r) => {
          if (!r.ok) throw new Error(String(r.status));
          return r.json() as Promise<Entry[]>;
        }),
      ),
    )
      .then((chunks) => {
        if (loadedKey !== key) return;
        const byRoute = new Map<string, Entry>();
        for (const chunk of chunks) {
          for (const item of chunk) {
            if (!byRoute.has(item.route)) byRoute.set(item.route, item);
          }
        }
        entries = [...byRoute.values()];
      })
      .catch(() => {
        if (loadedKey !== key) return;
        failed = true;
      });
  });

  const hits = $derived(entries ? search(entries, query) : []);
</script>

<svelte:head><title>{t(locale, "search")} · {t(locale, "brand")}</title></svelte:head>

<h1>{t(locale, "search")}{query ? `: ${query}` : ""}</h1>

{#if failed}
  <p role="alert">{t(locale, "search.failed")}</p>
{:else if !query}
  <p>{t(locale, "search.prompt")}</p>
{:else if entries}
  <p role="status">
    {hits.length === 0 ? t(locale, "search.none") : t(locale, "search.count").replace("{n}", String(hits.length))}
  </p>
  <ol class="results">
    {#each hits as hit (hit.entry.route)}
      {const hitLocale = $derived(hit.entry.locale)}
      <li lang={hitLocale ? langTag(hitLocale) : "en"} dir={hitLocale && isRtl(hitLocale) ? "rtl" : "ltr"}>
        <a href={href(hit.entry.route)}>{hit.entry.title}</a>
        {#if hitLocale}<span class="locale">{hitLocale}</span>{/if}
        <p>{hit.snippet}</p>
      </li>
    {/each}
  </ol>
{/if}

<style>
  .results {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .results li {
    margin-block: 1.25rem;
  }
  .results a {
    font-weight: 600;
    text-decoration: underline;
  }
  .results p {
    margin-block: 0.25rem 0;
    overflow-wrap: anywhere;
  }
  .locale {
    color: var(--mxi-color-muted);
    font-size: 0.875rem;
    margin-inline-start: 0.5rem;
  }
</style>
