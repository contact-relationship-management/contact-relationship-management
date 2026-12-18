<script lang="ts" generics="K extends string">
  // The edit form of one record (CRM-R38, CRM-R39), on Lily's RecordEditor: it sends only the
  // fields the person changed, so a save does not put back what someone else changed meanwhile.
  import { onDestroy, untrack } from "svelte";
  import {
    RecordEditor,
    createRecordDraft,
    type RecordField,
  } from "@lilydesignsystem/svelte-record-editor";
  import { errorMessage, fieldErrors } from "#lib/errors.js";
  import { t } from "#lib/i18n.svelte.js";

  interface Props {
    /** The start of the test ids: `contact` gives `contact-form` and `contact-save`. */
    name: string;
    /** Give a label as a getter, so it follows a change of language while the form is open. */
    fields: readonly RecordField<K>[];
    /** The record's values when the form opens; a later reload does not replace the draft. */
    values: Record<K, string>;
    /** Store the changed fields (`""` for one the person emptied); reject to keep the form open. */
    save: (patch: Partial<Record<K, string>>) => Promise<void>;
    /** Close the form: cancelled, or confirmed with nothing changed. */
    close: () => void;
  }
  let { name, fields, values, save, close }: Props = $props();

  const draft = untrack(() => createRecordDraft(fields, values));
  let editor = $state<{ reject: (errors: Partial<Record<K, string>>) => K | undefined }>();
  let busy = $state(false);
  let failed = $state<string | null>(null);
  let open = true;
  onDestroy(() => {
    open = false;
  });

  async function confirmed(patch: Partial<Record<K, string>>) {
    failed = null;
    // The service refuses an edit that names no field, and there is nothing to save.
    if (Object.keys(patch).length === 0) return close();
    busy = true;
    try {
      await save(patch);
    } catch (cause) {
      if (!open) return;
      failed = errorMessage(cause);
      const problems = fieldErrors(cause);
      const refused: Partial<Record<K, string>> = {};
      for (const { key } of fields) if (problems[key]) refused[key] = problems[key];
      editor?.reject(refused);
    } finally {
      busy = false;
    }
  }
</script>

<RecordEditor
  bind:this={editor}
  {draft}
  {busy}
  label={t("contact.edit")}
  onconfirm={({ patch }) => void confirmed(patch)}
  oncancel={close}
  data-testid={`${name}-form`}
>
  {#snippet actions({ busy, cancel })}
    <button type="submit" aria-disabled={busy ? "true" : undefined} data-testid={`${name}-save`}
      >{t("contact.editSave")}</button
    >
    <button type="button" aria-disabled={busy ? "true" : undefined} onclick={cancel}
      >{t("contact.editCancel")}</button
    >
  {/snippet}
  {#if failed}<p class="error" role="alert" data-testid="action-error">{failed}</p>{/if}
</RecordEditor>
