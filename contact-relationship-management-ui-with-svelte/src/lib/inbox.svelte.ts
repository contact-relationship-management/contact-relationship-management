/**
 * How many times this tab has changed the notifications inbox (CRM-R32). The layout's unread count
 * reads it, so the count is asked for again after an entry is marked read.
 */
export const inboxChanges = $state({ count: 0 });
