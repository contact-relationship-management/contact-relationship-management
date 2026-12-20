import { error } from "@sveltejs/kit";
import type { EntryGenerator, PageServerLoad } from "./$types";
import { DOC_PAGES } from "#lib/site.js";
import { render, source } from "#lib/server/content.js";
import { faqSchema, pageSchema } from "#lib/server/schema.js";
import { href } from "#lib/href.js";

export const entries: EntryGenerator = () =>
  DOC_PAGES.filter((d) => d.slug !== "").map((d) => ({ slug: d.slug }));

export const load: PageServerLoad = ({ params }) => {
  const doc = DOC_PAGES.find((d) => d.slug === params.slug);
  if (!doc) error(404, "Not found");
  const { title, html } = render(doc.path, href);
  const jsonLd =
    doc.slug === "faq"
      ? faqSchema(source(doc.path))
      : pageSchema({ title, route: `/${doc.slug}/`, locale: null });
  return { title, html, path: doc.path, jsonLd };
};
