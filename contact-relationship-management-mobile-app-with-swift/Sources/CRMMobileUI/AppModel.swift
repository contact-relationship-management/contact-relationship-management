// The app's state, in memory (MOB-1, MOB-2). Only `Settings` goes to UserDefaults; records and the token never leave
// the process.
import CRMCore
import Foundation
import Observation

/// What is stored on the device: the server, and where to sign in. None of it is a secret.
public struct Settings: Equatable, Sendable {
    public var server: String
    public var issuer: String
    public var clientID: String

    static let keys = (server: "crm.server", issuer: "crm.issuer", clientID: "crm.clientID")

    public static func load(from defaults: UserDefaults = .standard) -> Settings {
        Settings(
            server: defaults.string(forKey: keys.server) ?? "",
            issuer: defaults.string(forKey: keys.issuer) ?? "",
            clientID: defaults.string(forKey: keys.clientID) ?? "")
    }

    public func save(to defaults: UserDefaults = .standard) {
        defaults.set(server, forKey: Self.keys.server)
        defaults.set(issuer, forKey: Self.keys.issuer)
        defaults.set(clientID, forKey: Self.keys.clientID)
    }
}

/// A screen's load state.
enum Loadable<Value> {
    case idle
    case loading
    case loaded(Value)
    case failed(String)

    /// What to show while a load runs: a list already on screen stays, because it holds the refresh control, and taking
    /// it away cancels the refresh.
    var whileLoading: Loadable { if case .loaded = self { self } else { .loading } }

    /// What to show once a load that began from `before` ends with `result`. A cancelled one is not an error: what was
    /// there before comes back, unless a later load has answered since, and never a spinner with nothing behind it.
    func after(_ result: Result<Value, APIError>, from before: Loadable) -> Loadable {
        switch result {
        case .success(let value): return .loaded(value)
        case .failure(.cancelled):
            guard case .loading = self else { return self }
            if case .loading = before { return .idle }
            return before
        case .failure(let error): return .failed(error.message)
        }
    }
}

@MainActor
@Observable
public final class AppModel {
    public private(set) var settings: Settings
    private(set) var server: ServerURL?
    private(set) var issuer: ServerURL?
    /// The access token, in memory only (MOB-2).
    private(set) var token: String?
    /// The server answered without a token (MOB-5).
    private(set) var isDemo = false
    /// The last request answered `401`.
    private(set) var needsSignIn = false
    /// Which session this is: it changes on every sign-in and sign-out, and a change of server, issuer or client ID
    /// signs out. The screens holding records are rebuilt when it changes, and what an earlier session started is
    /// ignored (MOB-2).
    private(set) var session = 0

    /// True while the deployer supplies the settings (MOB-14): the fields are shown and cannot be edited.
    private(set) var isManaged = false
    /// A managed value that failed the check; nothing is used until the deployer fixes it (RCA-IN-2).
    private(set) var managedProblem: ManagedConfig?

    private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        settings = Settings.load(from: defaults)
        server = nil
        issuer = nil
        applyConfiguration()
    }

    /// Managed configuration wins while it is supplied; with none, the settings are what the user typed and saved.
    func applyConfiguration() {
        let before = (server, issuer, settings.clientID)
        managedProblem = nil
        let config = ManagedConfig.read(from: defaults)
        switch config {
        case .none:
            isManaged = false
            settings = Settings.load(from: defaults)
        case .managed(let server, let issuer, let clientID):
            isManaged = true
            settings = Settings(server: server, issuer: issuer, clientID: clientID)
        case .invalid:
            isManaged = true
            settings = Settings(server: "", issuer: "", clientID: "")
            managedProblem = config
        }
        if managedProblem != nil {
            server = nil
            issuer = nil
        } else {
            server = try? ServerURL(settings.server)
            let hasClient = !settings.clientID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            issuer = settings.issuer.isEmpty || !hasClient ? nil : try? ServerURL(settings.issuer)
        }
        // A token was issued to one client at one issuer, for one server.
        if before.0 != server || before.1 != issuer || before.2 != settings.clientID { signOut() }
    }

    var isConfigured: Bool { server != nil }
    /// Whether the user must sign in before anything is fetched.
    var mustSignIn: Bool { issuer != nil && (token == nil || needsSignIn) }

    var api: APIClient? { server.map { APIClient(server: $0, token: token) } }

    /// Checks and keeps `settings`; on a problem nothing changes and the problems come back by field.
    func apply(_ candidate: Settings) -> (server: ServerURLError?, issuer: ServerURLError?, clientIDMissing: Bool) {
        if isManaged { return (nil, nil, false) }
        let server = Result { () throws(ServerURLError) in try ServerURL(candidate.server) }
        let issuer: Result<ServerURL?, ServerURLError> =
            candidate.issuer.isEmpty ? .success(nil) : Result { () throws(ServerURLError) in try ServerURL(candidate.issuer) }
        let clientIDMissing =
            !candidate.issuer.isEmpty && candidate.clientID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        guard case .success(let newServer) = server, case .success(let newIssuer) = issuer, !clientIDMissing else {
            return (server.failure, issuer.failure, clientIDMissing)
        }
        let clientChanged = candidate.clientID != settings.clientID
        settings = candidate
        settings.save(to: defaults)
        if newServer != self.server || newIssuer != self.issuer || clientChanged { signOut() }
        self.server = newServer
        self.issuer = newIssuer
        return (nil, nil, false)
    }

    /// Keeps the token of a sign-in begun in session `started`, unless that session has since ended.
    func signedIn(_ token: String, startedIn started: Int) {
        guard started == session else { return }
        self.token = token
        needsSignIn = false
        session += 1
    }

    func signOut() {
        session += 1
        token = nil
        isDemo = false
        needsSignIn = false
    }

    /// Runs `call`, noting a demo server and a lapsed sign-in on the way.
    func run<T: Sendable>(_ call: @Sendable (APIClient) async throws(APIError) -> T) async -> Result<T, APIError> {
        guard let api else { return .failure(.badURL) }
        let started = session
        do {
            let value = try await call(api)
            if api.token == nil, started == session { isDemo = true }
            return .success(value)
        } catch {
            if error == .unauthorized, started == session { needsSignIn = true; isDemo = false }
            return .failure(error)
        }
    }
}

extension Result {
    var failure: Failure? { if case .failure(let error) = self { error } else { nil } }
}

extension APIError {
    /// The message to show (MOB-9).
    var message: String {
        switch self {
        case .unauthorized: S.signInNoIssuer
        case .maybeDone: S.t("error.maybeDone")
        case .problem(_, let message): message
        case .tooManyPages: S.t("error.tooManyPages")
        case .unsafeNextLink: S.t("error.unsafeNextLink")
        case .unreadable: S.t("error.unreadable")
        case .transport(let detail): detail
        case .cancelled: URLError(.cancelled).localizedDescription
        case .badURL: S.serverError(.unreadable)
        }
    }
}
