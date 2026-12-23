// Server-only Schema.org JSON-LD helpers for the static documentation site.
// All strings come from repository metadata and Markdown documents, never from reader input.
import { REPO_URL, SITE_URL, langTag } from "#lib/site.js";

const SOFTWARE_VERSION = "0.6.2";

const LICENSES = [
  "https://spdx.org/licenses/MIT.html",
  "https://spdx.org/licenses/Apache-2.0.html",
  "https://spdx.org/licenses/BSD-3-Clause.html",
  "https://spdx.org/licenses/GPL-2.0-only.html",
  "https://spdx.org/licenses/GPL-3.0-only.html",
  "https://spdx.org/licenses/OGL-UK-3.0.html",
  "https://spdx.org/licenses/CC-BY-SA-4.0.html",
];

/** Wrap JSON-LD in a `<script type="application/ld+json">` tag with `<`, `>`, and `&` escaped. */
export function jsonLdScript(data: unknown): string {
  const json = JSON.stringify(data)
    .replace(/</g, "\\u003c")
    .replace(/>/g, "\\u003e")
    .replace(/&/g, "\\u0026");
  return `<script type="application/ld+json">${json}</script>`;
}

/** Entity graph (`SoftwareApplication` + `WebSite`) for the home pages. */
export function homeSchema(locale: string | null): string {
  const inLanguage = locale ? langTag(locale) : "en";
  const searchBase = locale ? `/${locale}/search/` : "/search/";
  return jsonLdScript({
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": ["SoftwareApplication", "SoftwareSourceCode"],
        "@id": `${SITE_URL}/#software`,
        name: "Contact Relationship Management",
        applicationCategory: "BusinessApplication",
        applicationSubCategory: "Customer Relationship Management (CRM)",
        operatingSystem: "Linux, macOS, Windows, Web, iOS, Android",
        codeRepository: REPO_URL,
        url: `${SITE_URL}/`,
        softwareVersion: SOFTWARE_VERSION,
        license: LICENSES,
        programmingLanguage: ["Rust", "TypeScript", "Svelte", "Swift", "Kotlin", "SQL"],
        runtimePlatform: ["PostgreSQL 19", "Redis 8", "Node.js 26", "Rust 1.100.1"],
        isAccessibleForFree: true,
        offers: {
          "@type": "Offer",
          price: "0",
          priceCurrency: "USD",
        },
        author: {
          "@type": "Person",
          name: "Joel Parker Henderson",
        },
        creativeWorkStatus: "Demonstration software; synthetic data only, not ready for production",
        inLanguage,
      },
      {
        "@type": "WebSite",
        "@id": `${SITE_URL}/#website`,
        url: `${SITE_URL}/`,
        name: "Contact Relationship Management",
        about: { "@id": `${SITE_URL}/#software` },
        inLanguage,
        potentialAction: {
          "@type": "SearchAction",
          target: `${SITE_URL}${searchBase}?{search_term_string}`,
          "query-input": "required name=search_term_string",
        },
      },
    ],
  });
}

function stripMarkdown(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, (block) =>
      block
        .replace(/^```[^\n]*\n?/, "")
        .replace(/```$/, "")
        .trim(),
    )
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/\*([^*]+)\*/g, "$1")
    .replace(/\s*·\s*/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

/** `FAQPage` JSON-LD parsed directly from `docs/faq/index.md` `###` question headings. */
export function faqSchema(markdown: string): string {
  const mainEntity: {
    "@type": "Question";
    name: string;
    acceptedAnswer: { "@type": "Answer"; text: string };
  }[] = [];

  for (const section of markdown.split(/^## /m).slice(1)) {
    const parts = section.split(/^### /m).slice(1);
    for (const part of parts) {
      const nl = part.indexOf("\n");
      if (nl === -1) continue;
      const question = stripMarkdown(part.slice(0, nl));
      const answer = stripMarkdown(part.slice(nl + 1));
      if (!question || !answer) continue;
      mainEntity.push({
        "@type": "Question",
        name: question,
        acceptedAnswer: {
          "@type": "Answer",
          text: answer,
        },
      });
    }
  }

  return jsonLdScript({
    "@context": "https://schema.org",
    "@type": "FAQPage",
    "@id": `${SITE_URL}/faq/#faq`,
    url: `${SITE_URL}/faq/`,
    inLanguage: "en",
    isPartOf: { "@id": `${SITE_URL}/#website` },
    about: { "@id": `${SITE_URL}/#software` },
    mainEntity,
  });
}

/** `WebPage` JSON-LD for document, comparison, brief, production, privacy, and evaluate pages. */
export function pageSchema({
  title,
  route,
  locale,
}: {
  title: string;
  route: string;
  locale: string | null;
}): string {
  const url = `${SITE_URL}${encodeURI(route)}`;
  return jsonLdScript({
    "@context": "https://schema.org",
    "@type": "WebPage",
    "@id": `${url}#webpage`,
    url,
    name: title,
    inLanguage: locale ? langTag(locale) : "en",
    isPartOf: { "@id": `${SITE_URL}/#website` },
    about: { "@id": `${SITE_URL}/#software` },
  });
}
