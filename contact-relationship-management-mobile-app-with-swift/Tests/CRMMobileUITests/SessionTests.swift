import CRMCore
import Foundation
import Testing

@testable import CRMMobileUI

/// What was started under one session does not reach the next (MOB-2).
@Suite("MOB-2 an earlier session")
@MainActor
struct SessionTests {
    private func configured(_ body: (AppModel) async -> Void) async {
        let suite = "SessionTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set([ManagedConfig.keys.server: "https://crm.example.org"], forKey: ManagedConfig.key)
        await body(AppModel(defaults: defaults))
    }

    @Test func aSignInStartedBeforeASignOutSetsNoToken() async {
        await configured { model in
            let started = model.session
            model.signOut()
            model.signedIn("token", startedIn: started)
            #expect(model.token == nil)
            model.signedIn("token", startedIn: model.session)
            #expect(model.token == "token")
        }
    }

    @Test func aCurrentRefusalExplainsTheReturnToSignIn() async {
        await configured { model in
            #expect(!model.needsSignIn)
            model.signedIn("token", startedIn: model.session)
            _ = await model.run { _ throws(APIError) -> Int in throw .unauthorized }
            #expect(model.needsSignIn)
            #expect(S.signInExpired.contains("Sign in again"))
            model.signedIn("new", startedIn: model.session)
            #expect(!model.needsSignIn)
        }
    }

    @Test func aLateRefusalDoesNotAskTheNextSessionToSignIn() async {
        await configured { model in
            _ = await model.run { _ throws(APIError) -> Int in
                await model.signOut()
                throw .unauthorized
            }
            #expect(!model.needsSignIn)
        }
    }

    @Test func aLateAnswerDoesNotMarkTheNextSessionAsADemo() async {
        await configured { model in
            _ = await model.run { _ throws(APIError) -> Int in
                await model.signOut()
                return 1
            }
            #expect(!model.isDemo)
        }
    }
}
