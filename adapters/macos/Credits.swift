import Foundation

// Short provider tags and credit balance, spend and expiring part formatting.

func assignShortNames(_ accounts: [RawAccount]) -> [String] {
    let claudeCount = accounts.filter { $0.harness == "claude-code" }.count
    var used = Set<String>()
    return accounts.map { account in
        let prefixed: [String: (prefix: String, dot: String, initial: String, fallback: String)] = [
            "claude-code": ("Claude Code", ".claude-", "C", claudeCount > 1 ? "CD" : "CL"),
            "codex": ("Codex", ".codex-", "X", "CX"),
            "antigravity": ("Antigravity", ".antigravity-", "A", "AG"),
        ]
        let base: String
        if let rule = prefixed[account.harness] {
            let suffix = profileSuffix(name: account.name, prefix: rule.prefix, path: account.account, dot: rule.dot)
            base = suffix.map { rule.initial + String($0.prefix(1)).uppercased() } ?? rule.fallback
        } else if account.harness == "kiro" {
            base = "KI"
        } else if account.harness == "opencode" {
            base = account.name.lowercased().contains("openrouter") ? "OR" : "OC"
        } else {
            let alphanumeric = account.name.uppercased().filter { $0.isLetter || $0.isNumber }
            base = alphanumeric.count >= 2 ? String(alphanumeric.prefix(2)) : "AI"
        }

        var candidate = base
        var nextNumber = 2
        while used.contains(candidate) {
            candidate = "\(base)\(nextNumber)"
            nextNumber += 1
        }
        used.insert(candidate)
        return candidate
    }
}

private func profileSuffix(name: String, prefix: String, path: String, dot: String) -> String? {
    if name.hasPrefix(prefix + " ") {
        let rest = name.dropFirst(prefix.count + 1).trimmingCharacters(in: .whitespaces)
        if !rest.isEmpty {
            return rest
        }
    }
    let lastComponent = URL(fileURLWithPath: path).lastPathComponent
    if lastComponent.hasPrefix(dot), lastComponent.count > dot.count {
        return String(lastComponent.dropFirst(dot.count))
    }
    return nil
}

func formatCredits(_ raw: RawCredits?, now: Date) -> CreditView? {
    guard let raw, raw.unlimited || raw.left != nil else {
        return nil
    }
    let balance = raw.left ?? 0
    if !raw.unlimited && !balance.isFinite {
        return nil
    }
    let usable = raw.unlimited || balance > 0
    let text: String
    if raw.unlimited {
        text = "∞ cr"
    } else if raw.currency == "USD" {
        text = formatMoney(balance, currency: "USD")
    } else if balance > 0 && balance < 0.01 {
        text = "<0.01 cr"
    } else {
        let truncated = floor(balance * 100) / 100
        let formatter = NumberFormatter()
        formatter.locale = Locale(identifier: "en_US")
        formatter.numberStyle = .decimal
        formatter.minimumFractionDigits = 0
        formatter.maximumFractionDigits = 2
        let formatted = formatter.string(from: NSNumber(value: truncated)) ?? String(format: "%.2f", truncated)
        text = formatted + " cr"
    }

    var spentItems: [String] = []
    if let spentMonth = raw.spent_month, spentMonth.isFinite, spentMonth >= 0 {
        spentItems.append("\(formatMoney(spentMonth, currency: raw.currency)) this month")
    }
    if let spentTotal = raw.spent, spentTotal.isFinite, spentTotal >= 0 {
        spentItems.append("\(formatMoney(spentTotal, currency: raw.currency)) total")
    }

    let parts = (raw.parts ?? [])
        .filter { $0.left.isFinite && $0.left > 0 }
        .map { formatCreditPart($0, currency: raw.currency, now: now) }

    return CreditView(
        text: text,
        coinText: text.replacingOccurrences(of: " cr", with: " 🪙"),
        spokenText: text.replacingOccurrences(of: " cr", with: " credits"),
        level: usable ? .ok : .out,
        usable: usable,
        resetsAt: raw.resets.map { Date(timeIntervalSince1970: TimeInterval($0)) },
        spentText: spentItems.isEmpty ? nil : spentItems.joined(separator: " · "),
        parts: parts
    )
}

private func formatMoney(_ amount: Double, currency: String?) -> String {
    if currency == "USD" {
        if amount > 0 && amount < 0.01 {
            return "<$0.01"
        }
        let formatter = NumberFormatter()
        formatter.locale = Locale(identifier: "en_US")
        formatter.numberStyle = .currency
        formatter.currencyCode = "USD"
        formatter.currencySymbol = "$"
        return formatter.string(from: NSNumber(value: amount)) ?? String(format: "$%.2f", amount)
    }
    return currency.map { String(format: "%.2f %@", amount, $0) } ?? String(format: "%.2f cr", amount)
}

private func formatCreditPart(_ part: RawCreditPart, currency: String?, now: Date) -> String {
    let amount: String
    if currency == "USD" {
        amount = String(format: "$%.2f left", part.left)
    } else if let currency {
        amount = String(format: "%.2f %@ left", part.left, currency)
    } else {
        amount = String(format: "%.2f left", part.left)
    }
    return "\(part.name): \(amount)" + (part.expires.map { formatPartExpiry($0, now: now) } ?? "")
}

private func formatPartExpiry(_ epochSeconds: UInt64, now: Date) -> String {
    let seconds = Int(Date(timeIntervalSince1970: TimeInterval(epochSeconds)).timeIntervalSince(now))
    if seconds <= 0 {
        return " · expired"
    }
    if seconds >= 86400 {
        return " · expires in \(seconds / 86400)d"
    }
    if seconds >= 3600 {
        return " · expires in \(seconds / 3600)h"
    }
    return seconds >= 60 ? " · expires in \(seconds / 60)m" : " · expires in \(seconds)s"
}
