// MOB-6: an amount is exact, and a masked amount is not zero.
import Foundation

public enum MoneyError: Error, Equatable, Sendable {
    /// The amount text was not an optional `-` followed by digits.
    case notAnInteger(String)
}

public enum Money {
    /// ISO 4217 minor-unit exponents that differ from the usual 2, matching the Rust service and
    /// Svelte UI (`src/lib/money.ts`). Using CLDR's `NumberFormatter.maximumFractionDigits` would
    /// wrongly scale currencies whose display digits differ from ISO 4217 (e.g. `IQD`, `IRR`).
    private static let isoMinorDigits: [String: Int] = [
        "BIF": 0, "CLP": 0, "DJF": 0, "GNF": 0, "ISK": 0, "JPY": 0, "KMF": 0,
        "KRW": 0, "PYG": 0, "RWF": 0, "UGX": 0, "UYI": 0, "VND": 0, "VUV": 0,
        "XAF": 0, "XOF": 0, "XPF": 0,
        "BHD": 3, "IQD": 3, "JOD": 3, "KWD": 3, "LYD": 3, "OMR": 3, "TND": 3,
        "CLF": 4, "UYW": 4,
    ]

    /// How many ISO 4217 minor digits `currency` has; two when unknown or standard.
    public static func minorDigits(_ currency: String) -> Int {
        isoMinorDigits[currency.uppercased()] ?? 2
    }

    /// The amount `minorText` minor units of `currency`, exactly, as a `Decimal`.
    public static func decimal(minorText: String, currency: String) throws(MoneyError) -> Decimal {
        let digits = minorText.hasPrefix("-") ? minorText.dropFirst() : Substring(minorText)
        guard !digits.isEmpty, digits.allSatisfy({ $0.isASCII && $0.isNumber }),
            let minor = Decimal(string: minorText, locale: Locale(identifier: "en_US_POSIX"))
        else { throw .notAnInteger(minorText) }
        var scaled = Decimal()
        var value = minor
        let status = NSDecimalMultiplyByPowerOf10(&scaled, &value, Int16(-minorDigits(currency)), .plain)
        guard status == .noError else { throw .notAnInteger(minorText) }
        return scaled
    }

    /// The amount shown to a reader in `locale`; `nil` when the amount is masked (`minorText` is `nil`).
    public static func format(minorText: String?, currency: String, locale: Locale) throws(MoneyError) -> String? {
        guard let minorText else { return nil }
        let amount = try decimal(minorText: minorText, currency: currency)
        let code = currency.uppercased()
        let digits = minorDigits(code)
        let formatter = NumberFormatter()
        formatter.locale = locale
        formatter.generatesDecimalNumbers = true
        if Locale.commonISOCurrencyCodes.contains(code) {
            formatter.numberStyle = .currency
            formatter.currencyCode = code
            formatter.minimumFractionDigits = digits
            formatter.maximumFractionDigits = digits
            return formatter.string(from: amount as NSDecimalNumber)
        }
        formatter.numberStyle = .decimal
        formatter.minimumFractionDigits = digits
        formatter.maximumFractionDigits = digits
        return formatter.string(from: amount as NSDecimalNumber).map { "\($0) \(code)" }
    }
}
