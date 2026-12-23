import CRMCore
import Testing

@testable import CRMMobileUI

/// A pull to refresh, and a screen that goes away while it loads.
@Suite("A list screen's state")
struct LoadableTests {
    /// The list holds the refresh control, so replacing the list with a spinner cancelled the refresh it had begun.
    @Test func whatIsLoadedStaysOnScreenWhileItIsRefreshed() {
        #expect(shown(Loadable.loaded(1).whileLoading) == "loaded 1")
        #expect(shown(Loadable<Int>.idle.whileLoading) == "loading")
        #expect(shown(Loadable<Int>.failed("no").whileLoading) == "loading")
    }

    @Test func aCancelledLoadIsNotAnError() {
        let loading = Loadable<Int>.loading
        #expect(shown(loading.after(.failure(.cancelled), from: .idle)) == "idle")
        #expect(shown(loading.after(.failure(.cancelled), from: .failed("no"))) == "failed no")
        #expect(shown(Loadable.loaded(1).after(.failure(.cancelled), from: .loaded(1))) == "loaded 1")
    }

    /// Left at `loading`, a screen would show a spinner that nothing ends; `idle` loads when it is next shown.
    @Test func aCancelledLoadNeverLeavesASpinner() {
        #expect(shown(Loadable<Int>.loading.after(.failure(.cancelled), from: .loading)) == "idle")
    }

    /// A later load has answered by the time an earlier one reports that it was cancelled.
    @Test func aCancelledLoadDoesNotUndoALaterOne() {
        #expect(shown(Loadable.loaded(2).after(.failure(.cancelled), from: .loaded(1))) == "loaded 2")
    }

    @Test func anAnswerAndAFailureReplaceWhatWasShown() {
        #expect(shown(Loadable.loaded(1).after(.success(2), from: .loaded(1))) == "loaded 2")
        #expect(shown(Loadable.loaded(1).after(.failure(.transport("down")), from: .loaded(1))) == "failed down")
    }

    private func shown(_ state: Loadable<Int>) -> String {
        switch state {
        case .idle: "idle"
        case .loading: "loading"
        case .loaded(let value): "loaded \(value)"
        case .failed(let message): "failed \(message)"
        }
    }
}
