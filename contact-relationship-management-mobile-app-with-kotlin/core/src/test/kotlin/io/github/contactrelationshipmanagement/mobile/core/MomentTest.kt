package io.github.contactrelationshipmanagement.mobile.core

import java.time.ZoneId
import java.util.Locale
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** CRM-R117: an instant is shown in the reader's zone, on the reader's day. */
class MomentTest {
    private val sent = "2026-11-01T14:30:00Z"

    @Test fun theSameInstantIsADifferentDayInTwoZones() {
        val tokyo = Moment.local(sent, ZoneId.of("Asia/Tokyo"), Locale.UK)
        val lima = Moment.local(sent, ZoneId.of("America/Lima"), Locale.UK)
        assertTrue(tokyo.startsWith("1 Nov 2026") && tokyo.endsWith("23:30"), tokyo)
        assertTrue(lima.startsWith("1 Nov 2026") && lima.endsWith("09:30"), lima)
        val late = Moment.local("2026-11-01T20:00:00Z", ZoneId.of("Asia/Tokyo"), Locale.UK)
        assertTrue(late.startsWith("2 Nov 2026") && late.endsWith("05:00"), late)
    }

    @Test fun anOffsetAndAFractionAreRead() {
        val zone = ZoneId.of("UTC")
        assertEquals(Moment.local(sent, zone, Locale.UK), Moment.local("2026-11-01T23:30:00.250+09:00", zone, Locale.UK))
    }

    /** The hour after the clocks go back in London is the same wall time as the hour before, one instant later. */
    @Test fun aChangeOfSummerTimeIsFollowed() {
        val london = ZoneId.of("Europe/London")
        assertTrue(Moment.local("2026-10-25T00:30:00Z", london, Locale.UK).endsWith("01:30"))
        assertTrue(Moment.local("2026-10-25T01:30:00Z", london, Locale.UK).endsWith("01:30"))
    }

    @Test fun whatIsNotAnInstantIsShownAsSent() {
        assertEquals("yesterday", Moment.local("yesterday", ZoneId.of("UTC"), Locale.UK))
        assertEquals("2026-11-01", Moment.local("2026-11-01", ZoneId.of("UTC"), Locale.UK))
    }
}
