<script lang="ts">
  import { errorMessage } from "#lib/errors.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import { listWaitingJobs } from "#lib/api/crm.js";
  import type { WaitingJob } from "#lib/api/crm.js";
  import { t } from "#lib/i18n.svelte.js";
  import { formatDateTime } from "#lib/locale-format.js";

  // A read only: nothing here releases or clears a job (CRM-T384, CRM-T380).
  let jobs = $state<WaitingJob[] | null>(null);
  let read = $state(true);
  let truncated = $state(false);
  let error = $state<string | null>(null);

  let loadSeq = 0;

  async function load() {
    const seq = ++loadSeq;
    error = null;
    try {
      const data = await listWaitingJobs();
      if (seq !== loadSeq) return;
      jobs = data.jobs;
      read = data.read;
      truncated = data.truncated;
    } catch (cause) {
      if (seq === loadSeq) error = errorMessage(cause);
    }
  }

  $effect(() => {
    void load();
  });

  const columns = $derived([
    { id: "worker", header: t("jobs.worker") },
    { id: "attempts", header: t("jobs.attempts") },
    { id: "reason", header: t("jobs.reason") },
    { id: "queued", header: t("jobs.queuedAt") },
    { id: "since", header: t("jobs.waitingSince") },
  ]);
  const rows = $derived(
    (jobs ?? []).map((job) => ({
      id: job.id,
      worker: job.name,
      attempts: String(job.attempts),
      reason: job.reason ?? "",
      queued: formatDateTime(job.queued_at),
      since: formatDateTime(job.waiting_since),
    })),
  );
</script>

<svelte:head><title>{t("jobs.title")}</title></svelte:head>

<h1>{t("jobs.title")}</h1>
<p>{t("jobs.intro")}</p>

{#if error}
  <p class="error" role="alert" data-testid="error">{t("common.error")}: {error}</p>
{:else if jobs === null}
  <p>{t("common.loading")}</p>
{:else if !read}
  <p data-testid="jobs-not-read">{t("jobs.notRead")}</p>
{:else if jobs.length === 0}
  <p data-testid="jobs-none">{t("jobs.none")}</p>
{:else}
  {#if truncated}
    <p role="status" data-testid="jobs-truncated">{t("jobs.truncated")}</p>
  {/if}
  <DataTable label={t("jobs.title")} {columns} {rows} testid="jobs" />
  <p>{t("jobs.howTo")}</p>
{/if}
