package io.github.contactrelationshipmanagement.mobile.core

import java.net.URI
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertIs
import kotlin.test.assertNull

class SessionTest {
    private val endpoints = OidcEndpoints("https://id.example.org", "https://id.example.org/auth", "https://id.example.org/token")

    private fun stateOf(url: String): String =
        URI(url).rawQuery.split("&").first { it.startsWith("state=") }.substringAfter("=")

    @Test fun aMatchingCallbackIsExchangedOnce() {
        val session = Session()
        val state = stateOf(session.begin(endpoints, "c"))
        val first = session.complete("${Oidc.REDIRECT_URI}?code=abc&state=$state")
        assertIs<Session.Completion.Exchange>(first)
        assertEquals("abc", first.code)
        assertEquals(43, first.verifier.length)
        // A replay of the same callback finds no attempt in flight.
        assertIs<Session.Completion.Refused>(session.complete("${Oidc.REDIRECT_URI}?code=abc&state=$state"))
    }

    @Test fun aCallbackWithNoAttemptIsRefused() {
        assertIs<Session.Completion.Refused>(Session().complete("${Oidc.REDIRECT_URI}?code=abc&state=x"))
    }

    @Test fun aNewAttemptReplacesTheOld() {
        val session = Session()
        val old = stateOf(session.begin(endpoints, "c"))
        session.begin(endpoints, "c")
        assertIs<Session.Completion.Refused>(session.complete("${Oidc.REDIRECT_URI}?code=abc&state=$old"))
    }

    @Test fun signOutForgetsTheToken() {
        val session = Session()
        assertNull(session.accessToken)
        session.signedIn("t")
        assertEquals("t", session.accessToken)
        session.signOut()
        assertNull(session.accessToken)
    }

    @Test fun aBoundTokenIsGivenOnlyWhileItsSessionLasts() {
        val session = Session()
        // Signed out: a demo server is asked with no token, until someone signs in.
        val before = session.bound()
        assertNull(before())
        session.signedIn("first")
        assertFailsWith<SessionSuperseded> { before() }
        val first = session.bound()
        assertEquals("first", first())
        assertEquals("first", first(), "asked again for the next page")
        session.signOut()
        assertFailsWith<SessionSuperseded> { first() }
        // The next user's token is never what an earlier operation sends.
        session.signedIn("second")
        assertFailsWith<SessionSuperseded> { first() }
        assertEquals("second", session.bound()())
    }

    @Test fun onlyTheLatestSignInAttemptOfTheSessionOpensTheBrowser() {
        val session = Session()
        val slow = session.attempt()
        val quick = session.attempt()
        assertNull(session.begin(slow, endpoints, "c"), "an earlier press answered late")
        val url = assertNotNull(session.begin(quick, endpoints, "c"))
        assertIs<Session.Completion.Exchange>(session.complete("${Oidc.REDIRECT_URI}?code=abc&state=${stateOf(url)}"))
    }

    @Test fun anAttemptMadeBeforeASignOutOpensNothing() {
        val session = Session()
        val attempt = session.attempt()
        // Sign-out, or new settings (which sign out), while the identity provider was being asked.
        session.signOut()
        assertNull(session.begin(attempt, endpoints, "c"))
        assertIs<Session.Completion.Refused>(session.complete("${Oidc.REDIRECT_URI}?code=abc&state=x"))
        assertNotNull(session.begin(session.attempt(), endpoints, "c"))
    }

    @Test fun everySignInAndSignOutIsANewEpoch() {
        val session = Session()
        val seen = mutableListOf(session.epoch)
        session.signedIn("a")
        seen += session.epoch
        session.signOut()
        seen += session.epoch
        session.signedIn("b")
        seen += session.epoch
        assertEquals(seen.size, seen.toSet().size, "an answer for an earlier user would be accepted")
    }
}
