import type { WorkingWindow } from "./api/crm";

/** The most windows the service takes in one day (CRM-R45). */
const MAX_WINDOWS = 4;

/** `9:00` or `09:00` as `HH:MM`, up to `23:59`; `null` when it is not a time of day. */
function timeOf(text: string): string | null {
  const found = /^(\d{1,2}):(\d{2})$/.exec(text.trim());
  if (!found || Number(found[1]) > 23 || Number(found[2]) > 59) return null;
  return `${found[1]!.padStart(2, "0")}:${found[2]}`;
}

/**
 * One day's working hours as typed, `09:00-12:00, 13:00-17:00`: any dash, and a comma or semicolon
 * of any script. Blank is a day off. `null` when a window is not a start and a later end, when two
 * overlap, or when there are more than four.
 */
export function parseHours(text: string): WorkingWindow[] | null {
  if (!text.trim()) return [];
  const windows: WorkingWindow[] = [];
  for (const part of text.split(/[,;،؛、，；]/)) {
    const ends = part.split(/[-–—]/);
    const start = timeOf(ends[0] ?? "");
    // `24:00` ends the day; the hours after it are the next day's (CRM-T442).
    const end = ends[1]?.trim() === "24:00" ? "24:00" : timeOf(ends[1] ?? "");
    if (ends.length !== 2 || !start || !end || start >= end) return null;
    windows.push({ start, end });
  }
  windows.sort((a, b) => a.start.localeCompare(b.start));
  const overlaps = windows.some(
    (w, i) => i > 0 && windows[i - 1]!.end > w.start,
  );
  return overlaps || windows.length > MAX_WINDOWS ? null : windows;
}

/** The hours of a day as [`parseHours`] reads them. */
export const formatHours = (windows: readonly WorkingWindow[]): string =>
  windows.map((w) => `${w.start}-${w.end}`).join(", ");

/** Holidays as typed, one ISO date on each line, in order and each once; `null` when one is no day. */
export function parseHolidays(text: string): string[] | null {
  const days = text
    .split(/\s+/)
    .filter(Boolean)
    .map((day) => {
      const at = /^\d{4}-\d{2}-\d{2}$/.test(day)
        ? new Date(`${day}T00:00:00Z`)
        : new Date(NaN);
      // `2026-02-30` reads as 2 March, so the day must come back as it was written.
      return !Number.isNaN(at.getTime()) &&
        at.toISOString().slice(0, 10) === day
        ? day
        : null;
    });
  return days.includes(null) ? null : [...new Set(days as string[])].sort();
}
