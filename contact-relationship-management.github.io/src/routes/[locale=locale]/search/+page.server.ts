import type { EntryGenerator, PageServerLoad } from "./$types";
import { BRIEF_LOCALES } from "#lib/site.js";

export const entries: EntryGenerator = () => BRIEF_LOCALES.map((locale) => ({ locale }));

export const load: PageServerLoad = ({ params }) => ({
  title: "Search",
  locale: params.locale,
});
