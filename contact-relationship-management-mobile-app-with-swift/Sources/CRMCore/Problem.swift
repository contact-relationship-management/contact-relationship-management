// MOB-9: an error shows the service's words (an RFC 9457 problem document), or the status.
import Foundation

public enum APIError: Error, Equatable, Sendable {
    /// `401`: sign in again.
    case unauthorized
    /// `409` for a write the service already holds under the same `Idempotency-Key` (MOB-7): the first request is still
    /// running, or it made its change and its answer was lost. The write may have been made.
    case maybeDone
    /// Any other non-2xx answer, with the message to show.
    case problem(status: Int, message: String)
    /// A list longer than `Paging.maxPages` pages.
    case tooManyPages
    /// A next link to another origin, or one that could not be read.
    case unsafeNextLink(String)
    /// A body that was not the JSON expected.
    case unreadable(String)
    /// The request did not complete.
    case transport(String)
    /// The app stopped waiting (the screen went away, or a refresh was abandoned): nothing went wrong, so it is not shown.
    case cancelled
    /// The settings could not make a request URL.
    case badURL
}

public enum Problem {
    /// The message for a failed answer: the problem's `detail`, else its `title`, else the status.
    public static func message(status: Int, body: Data) -> String {
        if let object = try? JSONSerialization.jsonObject(with: body) as? [String: Any] {
            for key in ["detail", "title"] {
                if let text = object[key] as? String, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    return text
                }
            }
        }
        return "HTTP \(status)"
    }

    /// Whether the service refused a repeat of a write it already holds (MOB-7). Read from the fixed `error` code, never
    /// from the description.
    public static func maybeDone(status: Int, body: Data) -> Bool {
        guard status == 409, let object = try? JSONSerialization.jsonObject(with: body) as? [String: Any] else { return false }
        return object["error"] as? String == "idempotency"
    }

    /// The error for a non-2xx answer.
    public static func error(status: Int, body: Data) -> APIError {
        if status == 401 { return .unauthorized }
        if maybeDone(status: status, body: body) { return .maybeDone }
        return .problem(status: status, message: message(status: status, body: body))
    }
}
