package io.github.contactrelationshipmanagement.mobile

import android.app.Application
import android.content.Context
import android.content.RestrictionsManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.contactrelationshipmanagement.mobile.core.ACTIVITY_KINDS
import io.github.contactrelationshipmanagement.mobile.core.ActivityPayload
import io.github.contactrelationshipmanagement.mobile.core.ApiClient
import io.github.contactrelationshipmanagement.mobile.core.ApiException
import io.github.contactrelationshipmanagement.mobile.core.Contact
import io.github.contactrelationshipmanagement.mobile.core.ContactDetail
import io.github.contactrelationshipmanagement.mobile.core.DealBoard
import io.github.contactrelationshipmanagement.mobile.core.IdempotencyKey
import io.github.contactrelationshipmanagement.mobile.core.Listed
import io.github.contactrelationshipmanagement.mobile.core.ManagedConfig
import io.github.contactrelationshipmanagement.mobile.core.OidcClient
import io.github.contactrelationshipmanagement.mobile.core.Session
import io.github.contactrelationshipmanagement.mobile.core.SessionSuperseded
import io.github.contactrelationshipmanagement.mobile.core.Settings
import io.github.contactrelationshipmanagement.mobile.core.SettingsForm
import io.github.contactrelationshipmanagement.mobile.core.Ticket
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.withContext

internal fun CoroutineScope.sessionScope(): CoroutineScope = this + SupervisorJob(coroutineContext[Job])

/** A screen's data: in memory only (MOB-1). */
sealed interface Load<out T> {
    data object Idle : Load<Nothing>
    data object Loading : Load<Nothing>
    data class Loaded<T>(val value: T, val refreshing: Boolean = false) : Load<T>
    data class Failed(val message: Message) : Load<Nothing>

    val busy: Boolean get() = this is Loading || (this is Loaded && refreshing)

    /** No second request while the first is running. Keep the displayed list during a refresh. */
    fun starting(): Load<T>? = when {
        busy -> null
        this is Loaded -> copy(refreshing = true)
        else -> Loading
    }
}

enum class Tab { Contacts, Deals, Tickets, Server }

/** Only an initial launch with a configured demo server opens a list automatically. */
internal fun tabAfterSettingsChange(settings: Settings?, startup: Boolean): Tab =
    if (startup && settings != null && settings.oidc == null) Tab.Contacts else Tab.Server

sealed interface Screen {
    data class Home(val tab: Tab) : Screen
    data class ContactScreen(val pid: String) : Screen
    data class LogActivity(val pid: String) : Screen

    val listTab: Tab? get() = (this as? Home)?.tab?.takeUnless { it == Tab.Server }
}

/** The log-activity form. [key] is kept across retries until the activity is saved (MOB-7). */
data class LogForm(
    val kind: String = ACTIVITY_KINDS.first(),
    val summary: String = "",
    val summaryMissing: Boolean = false,
    val key: IdempotencyKey = IdempotencyKey(),
    val sending: Boolean = false,
    val sent: Boolean = false,
    val error: Message? = null,
) {
    /** A change to what would be sent is a new write, so it takes a new key (MOB-7). */
    fun withKind(kind: String): LogForm =
        if (sending || kind == this.kind) this else copy(kind = kind, sent = false, key = IdempotencyKey())

    fun withSummary(summary: String): LogForm =
        if (sending || summary == this.summary) this
        else copy(summary = summary, summaryMissing = false, sent = false, key = IdempotencyKey())

    fun acceptsReply(submitted: LogForm, pid: String, screen: Screen): Boolean =
        sending && key == submitted.key && screen == Screen.LogActivity(pid)

    /** While the form is being saved, Back and the tabs keep it on screen (MOB-7): the reply reaches the form that sent it. */
    fun holds(screen: Screen): Boolean = sending && screen is Screen.LogActivity

    /** The send failed: the same write is tried again, under the same key. */
    fun failed(error: Message): LogForm = copy(sending = false, error = error)
}

class CrmViewModel(application: Application) : AndroidViewModel(application) {
    private val store = SettingsStore(application)
    private val session = Session()

    var serverText by mutableStateOf("")
    var issuerText by mutableStateOf("")
    var clientIdText by mutableStateOf("")
    var formErrors by mutableStateOf<SettingsForm.Errors?>(null)
        private set
    /** True while the deployer supplies the settings (MOB-14): the fields are shown and cannot be edited. */
    var managed by mutableStateOf(false)
        private set
    var savedNotice by mutableStateOf(false)
        private set
    var settings by mutableStateOf<Settings?>(null)
        private set
    var signedIn by mutableStateOf(false)
        private set
    /** True when the server answered a request without a bearer token (MOB-5). */
    var isDemo by mutableStateOf(false)
        private set
    var signInMessage by mutableStateOf<Message?>(null)
        private set

    var screen by mutableStateOf<Screen>(Screen.Home(Tab.Server))
        private set
    var contacts by mutableStateOf<Load<Listed<Contact>>>(Load.Idle)
        private set
    var filter by mutableStateOf("")
    var detail by mutableStateOf<Load<ContactDetail>>(Load.Idle)
        private set
    var deals by mutableStateOf<Load<DealBoard.Grouped>>(Load.Idle)
        private set
    var tickets by mutableStateOf<Load<List<Ticket>>>(Load.Idle)
        private set
    var logForm by mutableStateOf(LogForm())
        private set

    private val browser = Channel<String>(Channel.BUFFERED)

    /** URLs to open in the system browser (MOB-4). */
    val browserRequests = browser.receiveAsFlow()

    private val requests = viewModelScope.sessionScope()

    private var initializedConfig = false
    private var detailSeq = 0

    init {
        applyConfiguration()
    }

    /**
     * Managed configuration wins while it is supplied; a supplied value that fails the check is an error, not a default
     * and not what was typed (MOB-14, RCA-IN-2). With none supplied, the settings are what the user typed and saved.
     */
    fun applyConfiguration() {
        val restrictions = getApplication<Application>().getSystemService(Context.RESTRICTIONS_SERVICE) as RestrictionsManager
        val bundle = restrictions.applicationRestrictions
        fun supplied(key: String): String? = if (bundle.containsKey(key)) bundle.getString(key).orEmpty() else null
        val server = supplied("server_url")
        val issuer = supplied("issuer_url")
        val clientId = supplied("client_id")
        when (val config = ManagedConfig.read(server, issuer, clientId)) {
            ManagedConfig.Result.None -> {
                val wasManaged = managed
                managed = false
                val saved = store.load()
                if (!initializedConfig || wasManaged) {
                    serverText = saved.server
                    issuerText = saved.issuer
                    clientIdText = saved.clientId
                }
                useSettings((SettingsForm.check(saved.server, saved.issuer, saved.clientId) as? SettingsForm.Result.Valid)?.settings)
                if (wasManaged) formErrors = null
            }
            is ManagedConfig.Result.Managed -> {
                managed = true
                serverText = server.orEmpty()
                issuerText = issuer.orEmpty()
                clientIdText = clientId.orEmpty()
                formErrors = null
                useSettings(config.settings)
            }
            is ManagedConfig.Result.Invalid -> {
                managed = true
                serverText = server.orEmpty()
                issuerText = issuer.orEmpty()
                clientIdText = clientId.orEmpty()
                formErrors = config.errors
                useSettings(null)
            }
        }
        initializedConfig = true
    }

    private fun useSettings(next: Settings?) {
        if (next == settings) return
        signOut()
        settings = next
        screen = Screen.Home(tabAfterSettingsChange(next, startup = !initializedConfig))
    }

    /**
     * A client for one operation: the server and the session's token as they are now, together. Once the session ends
     * the client sends nothing more, so a later session's token never goes to this server (MOB-2).
     */
    private fun client(): ApiClient? = settings?.let { s -> ApiClient(s.server, session.bound()) }

    fun saveSettings() {
        if (managed) return
        savedNotice = false
        when (val result = SettingsForm.check(serverText, issuerText, clientIdText)) {
            is SettingsForm.Result.Invalid -> formErrors = result.errors
            is SettingsForm.Result.Valid -> {
                formErrors = null
                store.save(SettingsStore.Saved(serverText, issuerText, clientIdText))
                useSettings(result.settings)
                savedNotice = true
            }
        }
    }

    /** True while the user's own navigation is held on the log form. A sign-out or new settings still leave it. */
    val holdingForm: Boolean get() = logForm.holds(screen)

    fun select(tab: Tab) {
        if (holdingForm) return
        screen = Screen.Home(tab)
        refreshList()
    }

    val visibleList: Load<*>? get() = when (screen.listTab) {
        Tab.Contacts -> contacts
        Tab.Deals -> deals
        Tab.Tickets -> tickets
        Tab.Server, null -> null
    }

    fun refreshList() {
        when (screen.listTab) {
            Tab.Contacts -> loadContacts()
            Tab.Deals -> loadDeals()
            Tab.Tickets -> loadTickets()
            Tab.Server, null -> Unit
        }
    }

    fun openContact(pid: String) {
        screen = Screen.ContactScreen(pid)
        loadDetail(pid)
    }

    fun openLog(pid: String) {
        if (holdingForm) return
        logForm = LogForm()
        screen = Screen.LogActivity(pid)
    }

    /**
     * Back: from a form to its contact, from a contact to the list. False when there is nowhere to go back to. A form
     * being saved stays, and the press is used up, so the system does not close the app either.
     */
    fun back(): Boolean = when (val current = screen) {
        is Screen.LogActivity -> { if (!holdingForm) openContact(current.pid); true }
        is Screen.ContactScreen -> { screen = Screen.Home(Tab.Contacts); true }
        is Screen.Home -> false
    }

    fun loadContacts() = load(contacts, { contacts = it }) { it.contacts() }

    fun loadDetail(pid: String) {
        val seq = ++detailSeq
        // Detail may belong to a different contact and must never carry over.
        load(Load.Idle, { if (seq == detailSeq) detail = it }) { it.contact(pid) }
    }

    fun loadDeals() = load(deals, { deals = it }) { DealBoard.group(it.pipelines(), it.deals()) }

    fun loadTickets() = load(tickets, { tickets = it }) { it.tickets() }

    private fun <T> load(before: Load<T>, set: (Load<T>) -> Unit, fetch: (ApiClient) -> T) {
        val pending = before.starting() ?: return
        val api = client() ?: return set(Load.Failed(Message(R.string.no_server)))
        set(pending)
        val epoch = session.epoch
        requests.launch {
            val answer = try {
                Result.success(withContext(Dispatchers.IO) { fetch(api) })
            } catch (e: ApiException) {
                Result.failure(e)
            } catch (e: SessionSuperseded) {
                return@launch
            }
            // Asked by an earlier session: neither its records nor its refusal belong to this one.
            if (epoch != session.epoch) return@launch
            answer.fold(
                onSuccess = {
                    if (session.accessToken == null) isDemo = true
                    signInMessage = null
                    set(Load.Loaded(it))
                },
                onFailure = {
                    val e = it as ApiException
                    val configured = settings?.oidc != null
                    when (val reason = Messages.backToSignIn(e, configured)) {
                        null -> set(Load.Failed(Messages.error(e, configured)))
                        else -> askToSignIn(reason)
                    }
                },
            )
        }
    }

    /** The server refused the session (MOB-9): back to the Server tab, which says why. */
    private fun askToSignIn(reason: Message) {
        signOut()
        signInMessage = reason
        screen = Screen.Home(Tab.Server)
    }

    fun setLogKind(kind: String) {
        logForm = logForm.withKind(kind)
    }

    fun setLogSummary(summary: String) {
        logForm = logForm.withSummary(summary)
    }

    /** Sends the form; a retry after a failure reuses the form's key (MOB-7). */
    fun sendLog(pid: String) {
        val form = logForm
        if (form.sending) return
        if (form.summary.isBlank()) {
            logForm = form.copy(summaryMissing = true)
            return
        }
        val api = client() ?: return
        logForm = form.copy(sending = true, error = null)
        val epoch = session.epoch
        requests.launch {
            val failure = try {
                withContext(Dispatchers.IO) { api.logActivity(ActivityPayload(form.kind, form.summary, "contact", pid), form.key) }
                null
            } catch (e: ApiException) {
                e
            } catch (e: SessionSuperseded) {
                return@launch
            }
            if (epoch != session.epoch || !logForm.acceptsReply(form, pid, screen)) return@launch
            if (failure == null) {
                loadDetail(pid)
                logForm = LogForm(kind = form.kind, sent = true)
                return@launch
            }
            val signInConfigured = settings?.oidc != null
            when (val reason = Messages.backToSignIn(failure, signInConfigured)) {
                null -> logForm = logForm.failed(Messages.error(failure, signInConfigured))
                else -> askToSignIn(reason)
            }
        }
    }

    fun signIn() {
        val oidc = settings?.oidc ?: run { signInMessage = Message(R.string.sign_in_not_configured); return }
        signInMessage = null
        // This press, in this session, with these settings (MOB-4): a later press, a sign-out or new settings while
        // the identity provider is being asked leaves this one with nothing to open and nothing to say.
        val attempt = session.attempt()
        val epoch = session.epoch
        requests.launch {
            try {
                val endpoints = withContext(Dispatchers.IO) { OidcClient(oidc).discover() }
                if (settings?.oidc != oidc) return@launch
                session.begin(attempt, endpoints, oidc.clientId)?.let { browser.send(it) }
            } catch (e: ApiException) {
                if (epoch == session.epoch && settings?.oidc == oidc) signInMessage = Messages.error(e)
            }
        }
    }

    /** The browser came back to the redirect URI (MOB-4). */
    fun completeSignIn(uri: String) {
        val oidc = settings?.oidc ?: return
        when (val completion = session.complete(uri)) {
            is Session.Completion.Refused -> signInMessage = Messages.callback(completion.error)
            is Session.Completion.Exchange -> {
                val epoch = session.epoch
                requests.launch {
                    try {
                        val token = withContext(Dispatchers.IO) {
                            OidcClient(oidc).exchange(completion.endpoints, completion.code, completion.verifier)
                        }
                        // Signed out or reconfigured while the code was being exchanged: the token is not used.
                        if (epoch != session.epoch) return@launch
                        session.signedIn(token.accessToken)
                        clearSessionData()
                        signedIn = true
                        isDemo = false
                        signInMessage = null
                        select(Tab.Contacts)
                    } catch (e: ApiException) {
                        if (epoch == session.epoch) signInMessage = Messages.error(e)
                    }
                }
            }
        }
    }

    fun noBrowser() {
        signInMessage = Message(R.string.sign_in_no_browser)
    }

    fun signOut() {
        session.signOut()
        // What was asked under the session that just ended is stopped; a request already on the wire is not read.
        requests.coroutineContext.cancelChildren()
        signedIn = false
        isDemo = false
        signInMessage = null
        clearSessionData()
        if (screen !is Screen.Home) screen = Screen.Home(Tab.Server)
    }

    /** Drops what was read, searched for or typed under a session (MOB-1, MOB-15). */
    private fun clearSessionData() {
        contacts = Load.Idle
        detail = Load.Idle
        deals = Load.Idle
        tickets = Load.Idle
        filter = ""
        logForm = LogForm()
    }
}
