package io.github.contactrelationshipmanagement.mobile

import io.github.contactrelationshipmanagement.mobile.core.SettingsForm
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ListRefreshTest {
    @Test fun changingSettingsWhileAwayDoesNotRefreshThePreviousTab() {
        fun settings(issuer: String) =
            (SettingsForm.check("https://crm.example.org", issuer, "mobile") as SettingsForm.Result.Valid).settings

        val demo = settings("")
        val withSignIn = settings("https://issuer.example.org")
        assertEquals(Tab.Contacts, tabAfterSettingsChange(demo, startup = true))
        assertEquals(Tab.Server, tabAfterSettingsChange(withSignIn, startup = true))
        assertEquals(Tab.Server, tabAfterSettingsChange(null, startup = true))
        for (next in listOf(demo, withSignIn, null)) {
            assertEquals(Tab.Server, tabAfterSettingsChange(next, startup = false))
        }
    }

    @Test fun refreshBelongsOnlyToTheThreeListScreens() {
        for (tab in listOf(Tab.Contacts, Tab.Deals, Tab.Tickets)) {
            assertEquals(tab, Screen.Home(tab).listTab)
        }
        assertNull(Screen.Home(Tab.Server).listTab)
        assertNull(Screen.ContactScreen("a").listTab)
        assertNull(Screen.LogActivity("a").listTab)
    }

    @Test fun aRefreshKeepsTheRowsAndCoalescesRepeatedRequests() {
        val rows = listOf("Earlier ticket")
        val loaded = Load.Loaded(rows)
        assertFalse(loaded.busy)
        val pending = checkNotNull(loaded.starting())
        assertEquals(Load.Loaded(rows, refreshing = true), pending)
        assertTrue(pending.busy)
        assertNull(pending.starting())
    }

    @Test fun anInitialLoadOrRetryStartsOnlyOnce() {
        assertEquals<Load<*>>(Load.Loading, Load.Idle.starting()!!)
        assertEquals<Load<*>>(Load.Loading, Load.Failed(Message(0)).starting()!!)
        assertNull(Load.Loading.starting())
    }
}
