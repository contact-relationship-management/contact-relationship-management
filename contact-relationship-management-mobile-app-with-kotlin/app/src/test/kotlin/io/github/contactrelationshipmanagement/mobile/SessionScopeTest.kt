package io.github.contactrelationshipmanagement.mobile

import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

class SessionScopeTest {
    @Test fun signOutCancelsOnlyRequestsAndClearingTheViewModelEndsTheScope() {
        val parent = Job()
        val viewModel = CoroutineScope(parent)
        val requests = viewModel.sessionScope()
        fun CoroutineScope.pendingWork() = launch(start = CoroutineStart.UNDISPATCHED) { awaitCancellation() }
        val unrelated = viewModel.pendingWork()
        val pending = requests.pendingWork()

        requests.coroutineContext.cancelChildren()
        assertTrue(pending.isCancelled)
        assertTrue(unrelated.isActive)
        assertTrue(requests.isActive)

        val next = requests.pendingWork()
        assertTrue(next.isActive)
        parent.cancel()
        assertTrue(next.isCancelled)
        assertFalse(requests.isActive)
    }
}
