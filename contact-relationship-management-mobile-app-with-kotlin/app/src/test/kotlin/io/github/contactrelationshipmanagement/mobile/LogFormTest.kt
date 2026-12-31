package io.github.contactrelationshipmanagement.mobile

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals

/** One write keeps one `Idempotency-Key` (MOB-7). */
class LogFormTest {
    @Test fun anEditIsANewWriteWithANewKey() {
        val form = LogForm()
        val other = form.withKind("meeting")
        val worded = other.withSummary("Rang back")
        assertNotEquals(form.key, other.key)
        assertNotEquals(other.key, worded.key)
        assertEquals("meeting", worded.kind)
        assertEquals("Rang back", worded.summary)
    }

    @Test fun onlyTheSubmittingDraftReceivesTheReply() {
        val form = LogForm().withSummary("Rang")
        val waiting = form.copy(sending = true)
        val screen = Screen.LogActivity("a")
        assertEquals(waiting, waiting.withSummary("Changed").withKind("note"))
        assertEquals(true, waiting.acceptsReply(form, "a", screen))
        assertEquals(false, waiting.acceptsReply(form, "a", Screen.LogActivity("b")))
        assertEquals(false, LogForm(sending = true).acceptsReply(form, "a", screen))
        val retry = waiting.failed(Message(0))
        assertEquals(retry, retry.withKind("call").withSummary("Rang"))
    }

    @Test fun aSaveInProgressKeepsTheUserOnTheForm() {
        val idle = LogForm().withSummary("Rang")
        val saving = idle.copy(sending = true)
        val screen = Screen.LogActivity("a")
        assertEquals(true, saving.holds(screen))
        assertEquals(false, idle.holds(screen))
        assertEquals(false, saving.failed(Message(0)).holds(screen))
        assertEquals(false, saving.holds(Screen.ContactScreen("a")))
    }

    @Test fun aRetryAfterAFailureKeepsTheKey() {
        val form = LogForm().withSummary("Rang back").copy(sending = true)
        val failed = form.failed(Message(0))
        assertEquals(form.key, failed.key)
        assertEquals(false, failed.sending)
    }
}
