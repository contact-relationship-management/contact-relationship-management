#if os(iOS)
import UIKit
#endif
// The app's screens: settings until a server is set, sign-in when the server needs it, then the tabs.
import CRMCore
import LilyThemes
import LilyUI
import SwiftUI

public struct RootView: View {
    @State private var model = AppModel()
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.scenePhase) private var scenePhase

    public init() {}

    public var body: some View {
        Group {
            if !model.isConfigured {
                NavigationStack { SettingsView(model: model) }
            } else if model.mustSignIn {
                NavigationStack { SignInView(model: model) }
            } else {
                // The screens holding records are rebuilt, empty, when the session changes (MOB-2). Settings is not,
                // so saving there stays on the screen.
                TabView {
                    Tab(S.tabContacts, systemImage: "person.2") { ContactsSplitView(model: model).id(model.session) }
                    Tab(S.tabDeals, systemImage: "chart.bar.doc.horizontal") {
                        NavigationStack { DealsView(model: model) }.id(model.session)
                    }
                    Tab(S.tabTickets, systemImage: "lifepreserver") {
                        NavigationStack { TicketsView(model: model) }.id(model.session)
                    }
                    Tab(S.tabSettings, systemImage: "gear") { NavigationStack { SettingsView(model: model) } }
                }
            }
        }
        .lilyTheme(colorScheme == .dark ? .dark : .light)
        .privacyCovered()
        .onChange(of: scenePhase) { _, phase in if phase == .active { model.applyConfiguration() } }
    }
}

/// MOB-15: no record text is selectable, and none is shown in the app switcher or while the screen is captured. The root
/// view takes this, and so does the content of every sheet: a sheet is drawn above the view that presents it.
private struct PrivacyCovered: ViewModifier {
    @Environment(\.scenePhase) private var scenePhase
    @State private var captured = false

    func body(content: Content) -> some View {
        content
            .textSelection(.disabled)
            .overlay { if scenePhase != .active || captured { PrivacyCover() } }
            #if os(iOS)
            .onAppear { captured = Self.isCaptured }
            .onReceive(NotificationCenter.default.publisher(for: UIScreen.capturedDidChangeNotification)) { _ in
                captured = Self.isCaptured
            }
            #endif
    }

    #if os(iOS)
    /// Recording or mirroring the screen (MOB-15).
    private static var isCaptured: Bool {
        UIApplication.shared.connectedScenes.contains { ($0 as? UIWindowScene)?.screen.isCaptured == true }
    }
    #endif
}

extension View {
    func privacyCovered() -> some View { modifier(PrivacyCovered()) }
}

/// A blank cover over every screen while the app is not in front or the screen is captured (MOB-15).
struct PrivacyCover: View {
    var body: some View {
        Rectangle().fill(.background).ignoresSafeArea().accessibilityHidden(true)
    }
}

/// The demo warning (MOB-5), shown above a list while the server answers without a token.
struct DemoBanner: View {
    let model: AppModel
    var body: some View {
        if model.isDemo {
            LilyAlert(kind: .warning, heading: S.demoHeading, message: S.demoBody, politeness: .polite)
        }
    }
}

/// A list screen's loading, failure and empty states around its content.
struct LoadView<Value, Content: View>: View {
    let state: Loadable<Value>
    let retry: () async -> Void
    @ViewBuilder let content: (Value) -> Content

    var body: some View {
        switch state {
        case .idle, .loading:
            ProgressView(S.loading).frame(maxWidth: .infinity, maxHeight: .infinity)
        case .failed(let message):
            VStack(alignment: .leading, spacing: 16) {
                LilyAlert(kind: .error, heading: S.problemTitle, message: message)
                Button(S.retry) { Task { await retry() } }
            }
            .padding()
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        case .loaded(let value):
            content(value)
        }
    }
}
