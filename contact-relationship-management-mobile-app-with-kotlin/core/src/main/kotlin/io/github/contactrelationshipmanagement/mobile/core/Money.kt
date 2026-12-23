package io.github.contactrelationshipmanagement.mobile.core

import java.math.BigDecimal
import java.text.DecimalFormat
import java.text.NumberFormat
import java.util.Currency
import java.util.Locale

/** An amount as shown (MOB-6). */
public sealed interface MoneyText {
    /** The amount is masked for this reader: shown as "Hidden", never as zero. */
    public data object Hidden : MoneyText

    /** The amount, formatted; [knownCurrency] is false when the platform does not know the code. */
    public data class Shown(val text: String, val knownCurrency: Boolean) : MoneyText

    /** The service sent text that is not an integer: an error, not zero. */
    public data class Malformed(val input: String) : MoneyText
}

public object Money {
    private val INTEGER = Regex("-?[0-9]+")

    /**
     * ISO 4217 minor-unit digits that are not the usual two, as in the service (CRM-D19), the web client and the iOS app.
     * The platform's own digits are for display and differ: Android gives `IQD` none where ISO 4217 has three, and an
     * amount scaled by them is wrong by a power of ten.
     */
    private val ISO_MINOR_DIGITS: Map<String, Int> = buildMap {
        for (code in listOf("BIF", "CLP", "DJF", "GNF", "ISK", "JPY", "KMF", "KRW", "PYG", "RWF", "UGX", "UYI", "VND", "VUV", "XAF", "XOF", "XPF")) {
            put(code, 0)
        }
        for (code in listOf("BHD", "IQD", "JOD", "KWD", "LYD", "OMR", "TND")) put(code, 3)
        for (code in listOf("CLF", "UYW")) put(code, 4)
    }

    /** Minor-unit digits of a code ISO_MINOR_DIGITS does not name: every other code, and one nobody knows. */
    private const val USUAL_DIGITS: Int = 2

    /** ISO 4217 minor-unit digits of [currency]; two when it is unknown. */
    public fun minorDigits(currency: String): Int = ISO_MINOR_DIGITS[currency.uppercase(Locale.ROOT)] ?: USUAL_DIGITS

    /** Formats `amount_minor_text` in [currency] for [locale], in decimal arithmetic, never through a float. */
    public fun format(amountMinorText: String?, currency: String, locale: Locale): MoneyText {
        if (amountMinorText == null) return MoneyText.Hidden
        if (!INTEGER.matches(amountMinorText)) return MoneyText.Malformed(amountMinorText)
        val minor = BigDecimal(amountMinorText)
        val known = knownCurrency(currency)
        val digits = minorDigits(currency)
        return if (known != null) {
            val format = NumberFormat.getCurrencyInstance(locale).apply {
                this.currency = known
                minimumFractionDigits = digits
                maximumFractionDigits = digits
            }
            MoneyText.Shown(format.format(minor.movePointLeft(digits)), knownCurrency = true)
        } else {
            val format = (NumberFormat.getNumberInstance(locale) as DecimalFormat).apply {
                minimumFractionDigits = digits
                maximumFractionDigits = digits
            }
            MoneyText.Shown("${format.format(minor.movePointLeft(digits))} $currency", knownCurrency = false)
        }
    }

    /** The platform's currency for [code], or null when it has none or no fixed minor-unit digits (a fund, gold). */
    private fun knownCurrency(code: String): Currency? {
        val currency = try {
            Currency.getInstance(code.uppercase(Locale.ROOT))
        } catch (_: IllegalArgumentException) {
            return null
        }
        return currency.takeIf { it.defaultFractionDigits >= 0 }
    }
}
