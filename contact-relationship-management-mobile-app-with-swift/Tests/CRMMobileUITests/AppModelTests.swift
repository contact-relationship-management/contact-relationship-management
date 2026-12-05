import CRMCore
import Foundation
import Testing

@testable import CRMMobileUI

@Suite("MOB-14 a change of configuration")
@MainActor
struct AppModelTests {
    private func managed(_ defaults: UserDefaults, clientID: String, issuer: String = "https://id.example.org") {
        defaults.set(
            [
                ManagedConfig.keys.server: "https://crm.example.org",
                ManagedConfig.keys.issuer: issuer,
                ManagedConfig.keys.clientID: clientID,
            ], forKey: ManagedConfig.key)
    }

    private func withDefaults(_ body: (UserDefaults) -> Void) {
        let suite = "AppModelTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        body(defaults)
    }

    @Test func aChangedClientIDSignsOut() {
        withDefaults { defaults in
            managed(defaults, clientID: "crm-mobile")
            let model = AppModel(defaults: defaults)
            model.signedIn("token", startedIn: model.session)
            managed(defaults, clientID: "crm-mobile-2")
            model.applyConfiguration()
            #expect(model.token == nil)
        }
    }

    @Test func anUnchangedConfigurationKeepsTheSignIn() {
        withDefaults { defaults in
            managed(defaults, clientID: "crm-mobile")
            let model = AppModel(defaults: defaults)
            model.signedIn("token", startedIn: model.session)
            model.applyConfiguration()
            #expect(model.token == "token")
        }
    }
}
