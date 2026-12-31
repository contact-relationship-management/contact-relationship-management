import { t } from "./i18n.svelte";

/**
 * A message a page wrote itself, already in the reader's language (for example "cards cannot move
 * between lanes here"). It is the one kind of `Error` whose text may be shown as it is.
 */
export class PageError extends Error {}

/**
 * Whether the service refused a repeat of a request it already holds (CRM-T343): the first one is
 * still running, or it made its change and the answer was lost. Either way the change may be made,
 * so the reader is told to look before sending it again. Read from the `error` member, which is a
 * fixed code, never from the description.
 */
function maybeDone(cause: unknown): boolean {
  if (statusOf(cause) !== 409) return false;
  const body = (cause as { body?: unknown } | null)?.body;
  return (body as { error?: unknown } | null)?.error === "idempotency";
}

/** The status a failed call carried, when it carried one. */
function statusOf(cause: unknown): number | null {
  const status = (cause as { status?: unknown } | null)?.status;
  return typeof status === "number" ? status : null;
}

/**
 * Whether the service refused quota standings because they credit a deal the reader may not open
 * (CRM-T445), told by its fixed code, never by the description.
 */
export function hidesDeals(cause: unknown): boolean {
  if (statusOf(cause) !== 403) return false;
  const body = (cause as { body?: unknown } | null)?.body;
  return (body as { error?: unknown } | null)?.error === "hidden_deals";
}

/** Whether the service refused to show something to this reader: not a failure to report. */
export function isRefusal(cause: unknown): boolean {
  return statusOf(cause) === 403;
}

/** The loaded value, or `null` when the reader is refused. Any other failure is thrown, so
 *  that it is shown: a failed load must not read as "there is none" (CRM-T546). */
export async function unlessRefused<T>(load: Promise<T>): Promise<T | null> {
  try {
    return await load;
  } catch (cause) {
    if (isRefusal(cause)) return null;
    throw cause;
  }
}

/** One part of a page loaded beside others: its value, or a refusal, or what to say failed. */
export type Section<T> =
  | { value: T; error: null; refused: false }
  | { value: null; error: null; refused: true }
  | { value: null; error: string; refused: false };

/** Load one part of a page without letting its failure take the other parts with it. */
export async function section<T>(load: Promise<T>): Promise<Section<T>> {
  try {
    return { value: await load, error: null, refused: false };
  } catch (cause) {
    return isRefusal(cause)
      ? { value: null, error: null, refused: true }
      : { value: null, error: errorMessage(cause), refused: false };
  }
}

/**
 * The text a page shows for a failed call: **never the service's own words**. What the service
 * says in `description` or in a problem's `detail` is written for a developer, in English, and can
 * name a record, a rule or a person; it is kept out of the page. The reader gets a fixed,
 * translated message chosen by what kind of failure it was (the status), or `fallback` when the
 * page has a more specific message of its own. A [`PageError`] is shown as written. A repeat the
 * service refused because the first request may have made its change is said before any
 * `fallback`: "could not save" would be wrong there.
 */
export function errorMessage(cause: unknown, fallback?: string): string {
  if (cause instanceof PageError) return cause.message;
  if (maybeDone(cause)) return t("error.maybeDone");
  if (fallback !== undefined) return fallback;
  const status = statusOf(cause);
  if (status === null) {
    // A network failure is a `TypeError` from `fetch`; anything else is not worth describing.
    return cause instanceof TypeError
      ? t("error.unavailable")
      : t("error.generic");
  }
  if (status === 400 || status === 422) return t("error.invalid");
  if (status === 401) return t("error.unauthorized");
  if (status === 403) return t("error.forbidden");
  if (status === 404) return t("error.notFound");
  if (status === 409) return t("error.conflict");
  if (status === 429) return t("error.tooMany");
  if (status >= 500) return t("error.unavailable");
  return t("error.generic");
}

/**
 * The members a failed call names as not accepted, as `{ member: message }`. The service's
 * validation `422` carries `errors: [{ pointer, detail }]` (RFC 9457); a pointer such as
 * `/display_name` names the member `display_name`. **Only the member is taken**: the message is a
 * fixed translated one, never the service's `detail`. A problem about the request as a whole has
 * no pointer and is left out (the page still shows [`errorMessage`]). Anything that is not such an
 * error gives `{}`.
 */
export function fieldErrors(cause: unknown): Record<string, string> {
  const body = (cause as { body?: unknown } | null)?.body;
  const list = (body as { errors?: unknown } | null)?.errors;
  if (!Array.isArray(list)) return {};
  const out: Record<string, string> = {};
  for (const item of list) {
    const { pointer } = (item ?? {}) as { pointer?: unknown };
    if (typeof pointer !== "string") continue;
    const member = pointer.replace(/^\//, "");
    if (member && !(member in out)) out[member] = t("error.fieldInvalid");
  }
  return out;
}
