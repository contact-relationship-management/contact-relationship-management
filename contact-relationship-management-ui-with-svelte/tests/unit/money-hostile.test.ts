// @vitest-environment node
// CRM-T373: money text typed by a person, or pasted, is read exactly or refused.
import { describe, expect, it } from "vitest";
import { formMinorText, minorToInput, parseDecimalInput } from "#lib/money.js";

/** A repeatable source of numbers below `bound` (mulberry32). */
function seeded(seed: number): (bound: number) => number {
  return (bound) => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) % bound;
  };
}

const LOCALES = ["en-001", "de-DE", "fr-FR", "hi-IN", "ar-EG", "fa-IR"];
const CURRENCIES = ["EUR", "JPY", "KWD"];
// Arabic-Indic digits and separators, a no-break space, a narrow one and the Arabic letter mark.
const PIECES = [
  ..."0123456789.,-+ 'e",
  ...[0x660, 0x661, 0x66b, 0x66c, 0xa0, 0x202f, 0x61c].map((code) =>
    String.fromCodePoint(code),
  ),
];

describe("hostile money text", () => {
  it("never throws from the reader, and gives only plain decimal text", () => {
    const below = seeded(364);
    for (let round = 0; round < 3_000; round += 1) {
      const text = Array.from(
        { length: below(14) },
        () => PIECES[below(PIECES.length)],
      ).join("");
      const decimal = parseDecimalInput(text, LOCALES[below(LOCALES.length)]);
      if (decimal !== null)
        expect(decimal, text).toMatch(/^-?[0-9]+([.][0-9]+)?$/);
    }
  });

  it("reads back exactly every amount it writes into an edit field", () => {
    const below = seeded(365);
    for (let round = 0; round < 300; round += 1) {
      const digits = Array.from({ length: 1 + below(18) }, () => below(10));
      const minor = String(BigInt(digits.join("")) * (below(2) ? 1n : -1n));
      const currency = CURRENCIES[below(CURRENCIES.length)];
      const locale = LOCALES[below(LOCALES.length)];
      const typed = minorToInput(minor, currency, locale);
      expect(
        formMinorText(typed, currency, locale).minor,
        `${minor} ${currency} ${locale} "${typed}"`,
      ).toBe(minor);
    }
  });
});
