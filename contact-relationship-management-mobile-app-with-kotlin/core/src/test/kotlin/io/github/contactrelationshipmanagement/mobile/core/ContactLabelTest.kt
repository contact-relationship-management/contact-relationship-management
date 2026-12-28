package io.github.contactrelationshipmanagement.mobile.core

import kotlin.test.Test
import kotlin.test.assertEquals

class ContactLabelTest {
    @Test fun onlyClosedUnwonDealsAreLost() {
        val open = Deal("d", "A", "USD", pipelinePid = "p", stagePid = "s", kanbanPosition = 0, won = false)
        val closed = open.copy(closedAt = "2026-12-28T09:00:00Z")
        assertEquals(false, open.isLost)
        assertEquals(true, closed.isLost)
        assertEquals(false, closed.copy(won = true).isLost)
    }

    @Test fun onlyTasksShowACompletionState() {
        val activity = Activity("a", "task", "Example", false, "2026-12-28T09:00:00Z", subjectKind = "contact", subjectPid = "c")
        for (done in listOf(false, true)) {
            assertEquals(done, activity.copy(done = done).taskDone)
            for (kind in listOf("call", "email", "meeting", "note")) {
                assertEquals(null, activity.copy(kind = kind, done = done).taskDone)
            }
        }
    }
}
