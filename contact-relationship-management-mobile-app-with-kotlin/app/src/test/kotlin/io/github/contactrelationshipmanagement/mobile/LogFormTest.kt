package io.github.contactrelationshipmanagement.mobile

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals

/** One write keeps one `Idempotency-Key` (MOB-7). */
class LogFormTest {
    @Test fun anEditIsANewWriteWithANewKey() {
        val form = LogForm()
        val other = form.withKind("call")
        val worded = other.withSummary("Rang back")
        assertNotEquals(form.key, other.key)
        assertNotEquals(other.key, worded.key)
        assertEquals("call", worded.kind)
        assertEquals("Rang back", worded.summary)
    }

    @Test fun aRetryAfterAFailureKeepsTheKey() {
        val form = LogForm().withSummary("Rang back").copy(sending = true)
        val failed = form.failed(Message(0))
        assertEquals(form.key, failed.key)
        assertEquals(false, failed.sending)
    }
}
