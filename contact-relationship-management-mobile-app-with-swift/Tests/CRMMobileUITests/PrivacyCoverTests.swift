import Foundation
import Testing

/// MOB-15: a sheet is drawn above the view that presents it, so the cover on that view does not reach it. This reads the
/// app's sources, because the cover on a presented screen cannot be seen from a test on macOS.
struct PrivacyCoverTests {
    private static let sources = URL(filePath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appending(path: "Sources/CRMMobileUI")

    /// The text of the first `{ … }` block at or after `start`.
    private static func block(in text: Substring) -> Substring? {
        guard let open = text.firstIndex(of: "{") else { return nil }
        var depth = 0
        for index in text[open...].indices {
            if text[index] == "{" { depth += 1 }
            if text[index] == "}" { depth -= 1 }
            if depth == 0 { return text[open...index] }
        }
        return nil
    }

    @Test func everyPresentedScreenCarriesThePrivacyCover() throws {
        var presentations = 0
        let files = try FileManager.default.contentsOfDirectory(at: Self.sources, includingPropertiesForKeys: nil)
        for file in files where file.pathExtension == "swift" {
            let text = try String(contentsOf: file, encoding: .utf8)
            for match in text.matches(of: /\.(sheet|fullScreenCover|popover)\(/) {
                presentations += 1
                let content = Self.block(in: text[match.range.upperBound...])
                #expect(content?.contains(".privacyCovered()") == true, "\(file.lastPathComponent): .\(match.1)")
            }
        }
        #expect(presentations > 0, "no presentation found: the search no longer matches the sources")
        let root = try String(contentsOf: Self.sources.appending(path: "RootView.swift"), encoding: .utf8)
        #expect(root.contains(".privacyCovered()"), "the root view")
    }
}
