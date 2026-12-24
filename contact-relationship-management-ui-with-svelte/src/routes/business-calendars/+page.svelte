<!--
  Business calendars (`/business-calendars`): working hours, a time zone and holidays (CRM-R45). An
  SLA policy may count its targets on one, chosen on `/sla-policies`. A save replaces the calendar.
-->
<script lang="ts">
  import { errorMessage } from "#lib/errors.js";
  import { ApiError } from "#lib/api/client.js";
  import { resource } from "#lib/resource.svelte.js";
  import {
    createBusinessCalendar,
    deleteBusinessCalendar,
    listBusinessCalendars,
    replaceBusinessCalendar,
    type BusinessCalendar,
    type WorkingWeek,
  } from "#lib/api/crm.js";
  import { i18n, t } from "#lib/i18n.svelte.js";
  import { formatNumber } from "#lib/locale-format.js";
  import { weekInfo } from "#lib/reader-calendar.js";
  import { formatHours, parseHolidays, parseHours } from "#lib/working-hours.js";

  type Day = keyof WorkingWeek;
  // Sunday first, as `weekInfo` counts; shown from the first day of the page's week.
  const DAYS: Day[] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
  const ordered = $derived.by(() => {
    const { firstDay } = weekInfo(i18n.locale);
    return [...DAYS.slice(firstDay), ...DAYS.slice(0, firstDay)];
  });
  const dayName = (day: Day, weekday: "long" | "short") =>
    // 1 January 2023 was a Sunday.
    new Intl.DateTimeFormat(i18n.locale, { weekday, timeZone: "UTC" }).format(
      new Date(Date.UTC(2023, 0, 1 + DAYS.indexOf(day))),
    );
  const blank = (): Record<Day, string> => ({ sun: "", mon: "", tue: "", wed: "", thu: "", fri: "", sat: "" });
  // Some engines leave UTC out of their own list.
  const ZONES = [...new Set([...Intl.supportedValuesOf("timeZone"), "UTC"])];

  const list = resource(listBusinessCalendars);
  const calendars = $derived(list.value ?? []);

  let editing = $state<BusinessCalendar | null>(null);
  let name = $state("");
  let zone = $state("");
  let hours = $state(blank());
  let holidays = $state("");
  let busy = $state(false);
  let error = $state<string | null>(null);

  function fill(calendar: BusinessCalendar | null) {
    editing = calendar;
    name = calendar?.name ?? "";
    zone = calendar?.timezone ?? "";
    hours = blank();
    if (calendar) for (const day of DAYS) hours[day] = formatHours(calendar.week[day]);
    holidays = calendar?.holidays.join("\n") ?? "";
    error = null;
  }

  async function save() {
    if (busy) return;
    error = null;
    const week: WorkingWeek = { mon: [], tue: [], wed: [], thu: [], fri: [], sat: [], sun: [] };
    for (const day of ordered) {
      const read = parseHours(hours[day]);
      if (read === null) {
        error = `${dayName(day, "long")}: ${t("bcal.hoursBad")}`;
        return;
      }
      week[day] = read;
    }
    if (DAYS.every((day) => week[day].length === 0)) {
      error = t("bcal.noHours");
      return;
    }
    const days = parseHolidays(holidays);
    if (days === null) {
      error = t("bcal.holidayBad");
      return;
    }
    const input = { name: name.trim(), timezone: zone.trim(), week, holidays: days };
    busy = true;
    try {
      if (editing) await replaceBusinessCalendar(editing.pid, input);
      else await createBusinessCalendar(input);
      fill(null);
      await list.reload();
    } catch (cause) {
      error =
        cause instanceof ApiError && cause.status === 422 ? t("bcal.refused") : errorMessage(cause);
    } finally {
      busy = false;
    }
  }

  async function remove(calendar: BusinessCalendar) {
    if (busy || !confirm(t("bcal.removeConfirm"))) return;
    error = null;
    busy = true;
    try {
      await deleteBusinessCalendar(calendar.pid);
      if (editing?.pid === calendar.pid) fill(null);
      await list.reload();
    } catch (cause) {
      error = cause instanceof ApiError && cause.status === 409 ? t("bcal.inUse") : errorMessage(cause);
    } finally {
      busy = false;
    }
  }
</script>

<h1>{t("nav.businessCalendars")}</h1>
<p class="muted">{t("bcal.hint")}</p>

{#if error}<p class="error" role="alert" data-testid="cal-error">{error}</p>{/if}

{#if list.error}
  <p class="error" data-testid="error">{t("common.error")}: {list.error}</p>
{:else if list.value === null}
  <p class="muted">{t("common.loading")}</p>
{:else}
  <form
    class="panel"
    data-testid="cal-form"
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <label>
      {t("common.name")}
      <input bind:value={name} required data-testid="cal-name" />
    </label>
    <label>
      {t("org.timeZone")}
      <input bind:value={zone} required list="cal-zones" autocomplete="off" data-testid="cal-zone" />
    </label>
    <datalist id="cal-zones">
      {#each ZONES as option (option)}<option value={option}></option>{/each}
    </datalist>
    <fieldset aria-describedby="cal-hours-hint">
      <legend>{t("bcal.hours")}</legend>
      <p class="muted small" id="cal-hours-hint">{t("bcal.hoursHint")}</p>
      <div class="days">
        {#each ordered as day (day)}
          <label>
            {dayName(day, "long")}
            <input bind:value={hours[day]} dir="ltr" autocomplete="off" data-testid={`cal-${day}`} />
          </label>
        {/each}
      </div>
    </fieldset>
    <label>
      {t("bcal.holidays")}
      <textarea bind:value={holidays} rows="4" dir="ltr" data-testid="cal-holidays"></textarea>
    </label>
    <button type="submit" disabled={busy} data-testid="cal-save">
      {editing ? t("sla.save") : t("bcal.add")}
    </button>
    {#if editing}
      <button type="button" onclick={() => fill(null)}>{t("sla.cancel")}</button>
    {/if}
  </form>

  {#if calendars.length === 0}
    <p class="muted" data-testid="cal-none">{t("bcal.none")}</p>
  {:else}
    <div class="table-scroll">
      <table data-testid="cal-list">
        <thead>
          <tr>
            <th>{t("common.name")}</th>
            <th>{t("bcal.zone")}</th>
            <th>{t("bcal.hours")}</th>
            <th>{t("bcal.holidayCount")}</th>
            <th>{t("nav.slaPolicies")}</th>
            <th>{t("common.actions")}</th>
          </tr>
        </thead>
        <tbody>
          {#each calendars as calendar (calendar.pid)}
            <tr data-testid="cal-row">
              <td>{calendar.name}</td>
              <td>{calendar.timezone}</td>
              <td>
                {#each ordered.filter((day) => calendar.week[day].length > 0) as day (day)}
                  <div class="hours">{dayName(day, "short")} <bdi dir="ltr">{formatHours(calendar.week[day])}</bdi></div>
                {/each}
              </td>
              <td>{formatNumber(calendar.holidays.length)}</td>
              <td>{formatNumber(calendar.in_use)}</td>
              <td>
                <button type="button" disabled={busy} onclick={() => fill(calendar)}>{t("sla.change")}</button>
                <button type="button" disabled={busy} onclick={() => void remove(calendar)}>{t("sla.remove")}</button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
{/if}

<style>
  .days {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(16rem, 100%), 1fr));
    gap: 0.5rem 1rem;
  }
  .hours {
    white-space: nowrap;
  }
  .days label {
    display: flex;
    flex-direction: column;
  }
</style>
