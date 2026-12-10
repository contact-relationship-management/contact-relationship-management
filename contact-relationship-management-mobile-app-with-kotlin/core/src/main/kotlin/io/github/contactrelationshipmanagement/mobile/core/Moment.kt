package io.github.contactrelationshipmanagement.mobile.core

import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeParseException
import java.time.format.FormatStyle
import java.util.Locale

/**
 * An instant the service sent, shown in the reader's zone (CRM-R117). The service sends RFC 3339 text in UTC; shown as
 * sent, a call made at 23:30 in Tokyo reads as the afternoon of the day before.
 */
public object Moment {
    /** [text] as a date and time in [zone] for a reader in [locale]; [text] itself when it is not an instant. */
    public fun local(text: String, zone: ZoneId, locale: Locale): String {
        val at = try {
            OffsetDateTime.parse(text)
        } catch (_: DateTimeParseException) {
            return text
        }
        return DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
            .withLocale(locale)
            .format(at.atZoneSameInstant(zone))
    }
}
