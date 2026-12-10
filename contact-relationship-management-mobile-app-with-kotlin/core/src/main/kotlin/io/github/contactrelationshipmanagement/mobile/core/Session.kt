package io.github.contactrelationshipmanagement.mobile.core

/**
 * The signed-in state, in memory only (MOB-2): the access token, and the one sign-in attempt in flight. Nothing here is
 * written to storage; a new process starts signed out.
 */
/**
 * A request was made for a session that has since ended (sign-out, another sign-in, new settings). It is thrown
 * before the request is sent, so the token goes nowhere (MOB-2).
 */
public class SessionSuperseded : RuntimeException("the session this request was made for has ended")

public class Session {
    @Volatile public var accessToken: String? = null
        private set

    /**
     * Which signed-in state this is: it changes on every sign-in and sign-out. A request takes it when it starts, and
     * its answer is dropped if it has changed, so one user's answer never fills another's screen (MOB-2).
     */
    @Volatile public var epoch: Int = 0
        private set

    private var pending: Pending? = null
    private var attempts = 0

    /** One press of "sign in": which press it was, and the session it was made in (MOB-4). */
    public class Attempt internal constructor(internal val id: Int, internal val epoch: Int)

    /**
     * The token of the session as it is now, for one operation. Asked before each request, it gives that token while
     * the session lasts and throws [SessionSuperseded] once it has ended, so an operation that began under one
     * session, and the server it was built for, never sends a later session's token (MOB-2).
     */
    @Synchronized
    public fun bound(): () -> String? {
        val token = accessToken
        val at = epoch
        return {
            if (epoch != at) throw SessionSuperseded()
            token
        }
    }

    /** Notes a new sign-in attempt. Any earlier one can no longer open the browser. */
    @Synchronized
    public fun attempt(): Attempt {
        attempts += 1
        return Attempt(attempts, epoch)
    }

    /**
     * Starts the sign-in of [attempt]: the URL to open, or null when a later attempt was made, or the user signed out
     * or the settings changed, while the identity provider was being asked (MOB-4). Then nothing is opened.
     */
    @Synchronized
    public fun begin(attempt: Attempt, endpoints: OidcEndpoints, clientId: String): String? =
        if (attempt.id != attempts || attempt.epoch != epoch) null else begin(endpoints, clientId)

    private data class Pending(val request: AuthorizationRequest, val endpoints: OidcEndpoints)

    /** Starts a sign-in: the URL to open in the browser. An earlier attempt is forgotten. */
    @Synchronized
    public fun begin(endpoints: OidcEndpoints, clientId: String): String {
        val request = Oidc.authorizationRequest(endpoints, clientId)
        pending = Pending(request, endpoints)
        return request.url
    }

    /** What to exchange, if [callbackUri] answers the attempt in flight. The attempt is used up either way. */
    @Synchronized
    public fun complete(callbackUri: String): Completion {
        val attempt = pending ?: return Completion.Refused(Oidc.Callback.Error(Oidc.Callback.Reason.StateMismatch))
        pending = null
        return when (val callback = Oidc.parseCallback(callbackUri, attempt.request.state)) {
            is Oidc.Callback.Code -> Completion.Exchange(attempt.endpoints, callback.code, attempt.request.verifier)
            is Oidc.Callback.Error -> Completion.Refused(callback)
        }
    }

    @Synchronized
    public fun signedIn(token: String) {
        accessToken = token
        epoch += 1
    }

    @Synchronized
    public fun signOut() {
        accessToken = null
        epoch += 1
        pending = null
    }

    public sealed interface Completion {
        public data class Exchange(val endpoints: OidcEndpoints, val code: String, val verifier: String) : Completion
        public data class Refused(val error: Oidc.Callback.Error) : Completion
    }
}
