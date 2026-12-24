<script lang="ts">
  import { errorMessage } from "#lib/errors.js";
  import DataTable from "#lib/components/DataTable.svelte";
  import { actOnWaitingJob, listWaitingJobs } from "#lib/api/crm.js";
  import type { JobAct, WaitingJob } from "#lib/api/crm.js";
  import { t } from "#lib/i18n.svelte.js";
  import { formatDateTime } from "#lib/locale-format.js";
  import { createIntents } from "#lib/intent.js";

  // The jobs a person must decide about: run one again, or clear it (CRM-T384).
  let jobs = $state<WaitingJob[] | null>(null);
  let read = $state(true);
  let truncated = $state(false);
  let error = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  let done = $state<JobAct | null>(null);
  let acting = $state(false);
  let selectedId = $state<string | null>(null);
  const selected = $derived(
    (jobs ?? []).find((job) => job.id === selectedId) ?? null,
  );
  // One key per job and act across retries (CRM-T52).
  const intentFor = createIntents();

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

  async function act(job: WaitingJob, what: JobAct) {
    if (acting) return;
    if (what === "clear" && !confirm(t("jobs.clearConfirm"))) return;
    acting = true;
    actionError = null;
    done = null;
    try {
      const intent = intentFor(`${what} ${job.id}`);
      await actOnWaitingJob(job.id, what, intent.keyFor(null));
      intent.done();
      selectedId = null;
      done = what;
    } catch (cause) {
      actionError =
        what === "release" && (cause as { status?: unknown })?.status === 422
          ? t("jobs.cannotRun")
          : errorMessage(cause);
    } finally {
      acting = false;
    }
    // Also after a refusal: someone else may have dealt with it.
    await load();
  }

  const columns = $derived([
    { id: "worker", header: t("jobs.worker") },
    { id: "campaign", header: t("attr.campaign") },
    { id: "attempts", header: t("jobs.attempts") },
    { id: "reason", header: t("jobs.reason") },
    { id: "queued", header: t("jobs.queuedAt") },
    { id: "since", header: t("jobs.waitingSince") },
  ]);
  const rows = $derived(
    (jobs ?? []).map((job) => ({
      id: job.id,
      worker: job.name,
      campaign: job.campaign_name ?? "",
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
{:else}
  {#if done}
    <p role="status" data-testid="jobs-done">
      {t(done === "release" ? "jobs.released" : "jobs.cleared")}
    </p>
  {/if}
  {#if actionError}
    <p class="error" role="alert" data-testid="action-error">{actionError}</p>
  {/if}
  {#if jobs.length === 0}
    <p data-testid="jobs-none">{t("jobs.none")}</p>
  {:else}
    {#if truncated}
      <p role="status" data-testid="jobs-truncated">{t("jobs.truncated")}</p>
    {/if}
    <DataTable
      label={t("jobs.title")}
      {columns}
      {rows}
      onselect={(id) => (selectedId = id)}
      testid="jobs"
    />
    {#if selected}
      <div class="panel" data-testid="job-actions">
        <strong>{selected.campaign_name ?? selected.name}</strong>
        <button
          type="button"
          disabled={acting}
          onclick={() => void act(selected, "release")}
        >
          {t("jobs.release")}
        </button>
        <button
          type="button"
          disabled={acting}
          onclick={() => void act(selected, "clear")}
        >
          {t("jobs.clear")}
        </button>
      </div>
    {/if}
    <p>{t("jobs.howTo")}</p>
  {/if}
{/if}
