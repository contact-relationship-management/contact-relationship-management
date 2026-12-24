// The hours and holidays a person types on /business-calendars (CRM-T441).
import { describe, expect, it } from "vitest";
import {
  formatHours,
  parseHolidays,
  parseHours,
} from "../../src/lib/working-hours";

describe("a day's hours", () => {
  it("reads windows in any order, dash and comma, and writes them back", () => {
    const read = parseHours("13:00 – 17:30、9:00-12:00")!;
    expect(read).toEqual([
      { start: "09:00", end: "12:00" },
      { start: "13:00", end: "17:30" },
    ]);
    expect(parseHours(formatHours(read))).toEqual(read);
    expect(parseHours("  ")).toEqual([]);
    expect(parseHours("18:00-24:00")).toEqual([
      { start: "18:00", end: "24:00" },
    ]);
    // One window may start as another ends.
    expect(parseHours("09:00-12:00, 12:00-13:00")).toHaveLength(2);
  });

  it.each([
    "9",
    "09:00",
    "09:00-",
    "17:00-09:00",
    "09:00-09:00",
    "24:00-24:00",
    "09:00-24:01",
    "18:00-24:00, 22:00-23:00",
    "09:60-10:00",
    "09:00-12:00,",
    "09:00-12:00-13:00",
    "09:00-12:00, 11:00-13:00",
    "01:00-02:00,03:00-04:00,05:00-06:00,07:00-08:00,09:00-10:00",
  ])("refuses %s", (text) => expect(parseHours(text)).toBeNull());
});

describe("holidays", () => {
  it("are put in order, each once", () => {
    expect(parseHolidays("2027-01-01\n2026-12-25\r\n\n2027-01-01 ")).toEqual([
      "2026-12-25",
      "2027-01-01",
    ]);
    expect(parseHolidays("")).toEqual([]);
  });

  it.each(["25/12/2026", "2026-02-30", "2026-13-01", "2026-12-25 Christmas"])(
    "refuses %s",
    (text) => expect(parseHolidays(text)).toBeNull(),
  );
});
