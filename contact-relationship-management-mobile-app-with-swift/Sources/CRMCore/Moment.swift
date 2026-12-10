// An instant the service sent, shown in the reader's zone (CRM-R117). The service sends RFC 3339 text in UTC; shown as
// sent, a call made at 23:30 in Tokyo reads as the afternoon of the day before.
import Foundation

public enum Moment {
    /// `text` as a date and time in `zone` for a reader in `locale`; `text` itself when it is not an instant.
    public static func local(_ text: String, zone: TimeZone, locale: Locale) -> String {
        guard let at = instant(text) else { return text }
        var style = Date.FormatStyle(date: .abbreviated, time: .shortened)
        style.timeZone = zone
        style.locale = locale
        return at.formatted(style)
    }

    /// The instant `text` names, with or without a fraction of a second.
    public static func instant(_ text: String) -> Date? {
        for options: ISO8601DateFormatter.Options in [[.withInternetDateTime, .withFractionalSeconds], [.withInternetDateTime]] {
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = options
            if let at = formatter.date(from: text) { return at }
        }
        return nil
    }
}
