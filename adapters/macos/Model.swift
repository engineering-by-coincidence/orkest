import Foundation

/*
 Derived display rules (stated in one place):
 - Short names (Claude): claude-code -> "CL" (sole default), "CD" (default among multiple), or "C" + uppercase profile initial.
 - Short names (others): codex -> "CX" ("X" + initial), antigravity -> "AG" ("A" + initial), kiro -> "KI", opencode -> "OR"/"OC".
 - Short name collisions append 2, 3, ...; multi-pool tags use the uppercase initial of shortPoolName.
 - Passed reset: resets <= now marks awaitingRefresh = true and exhausted = false (.awaiting when left <= 0.5).
 - Window levels: left <= 0.5 -> .out, < 20 -> .low, < 50 -> .mid, >= 50 -> .ok.
 - Credit levels: unlimited or left > 0 -> .ok, otherwise .out.
 - Parent & sub-pools: an unnamed pool (name == nil) bounds all models; named pools beside it are bounded by parent + own windows.
 - Independent pools: when no unnamed pool exists, every named pool is independent.
 - Blocking: an exhausted longer window (or equal-duration parent window) blocks shorter windows in that pool.
 - Expiring (⏳): a verified >= 1440m window in the last 20% of its period with >= 5% left.
 - Window & pool order: windows sort shortest minutes first; the unnamed parent pool sorts before named sub-pools.
 - Spend-next ranking: (1) expiring by %/h, (2) available >= 10% by min(pace, availableNow) (unverified lower),
   (3) Codex on credits, (4) available < 10%, (5) blocked soonest back first, (6) accounts with no windows.
 - Redundant sub-pools with the same status, score and available percentage as their parent hide from the ranking.
 */

enum BarStyle: String {
    case full
    case compact
    case icon

    var next: BarStyle {
        switch self {
        case .full:
            return .compact
        case .compact:
            return .icon
        case .icon:
            return .full
        }
    }
}

enum QuotaLevel: String {
    case ok
    case mid
    case low
    case out
    case awaiting
    case error
}

enum QuotaSymbols {
    static let skull = "\u{2620}\u{FE0E}"
    static let expiring = "\u{23F3}"
}

struct CreditView {
    let text: String
    let coinText: String
    let spokenText: String
    let level: QuotaLevel
    let usable: Bool
    let resetsAt: Date?
    let spentText: String?
    let parts: [String]
}

struct GaugeView {
    let pct: Double
    let level: QuotaLevel
    let resetsAt: Date?
    let exhausted: Bool
    let expiring: Bool
    let awaitingRefresh: Bool
}

struct PoolPillView {
    let tag: String?
    let short: GaugeView?
    let weekly: GaugeView?
    let credits: CreditView?
}

struct ProviderPillView {
    let label: String
    let pools: [PoolPillView]
    let stale: Bool
}

struct WindowRowView {
    let label: String
    let shortLabel: String
    let minutes: UInt32?
    let pct: Double
    let level: QuotaLevel
    let resetsAt: Date?
    let exhausted: Bool
    let awaitingRefresh: Bool
    let blockedBy: String?
    let pace: Double?
}

struct AccountView {
    let id: String
    let harness: String
    let label: String
    let short: String
    let plan: String?
    let readAt: Date?
    let ageText: String?
    let problem: String?
    let stale: Bool
    let headlineLevel: QuotaLevel
    let windows: [WindowRowView]
    let credits: CreditView?
    let pillCredits: CreditView?
    let pillWeeklyReset: Date?
    let bankedResets: UInt64?
}

struct LaneView {
    var label: String
    let status: String
    let surplusPts: Int?
    let availableNowPct: Double
    let expiring: Bool
    let expiresAt: Date?
    let lowRoom: Bool
    let blockedUntil: Date?
    let stale: Bool
    let awaitingRefresh: Bool
    let advice: String
}

struct QuotaModel {
    let now: Date
    let updatedAt: Date?
    let accounts: [AccountView]
    let pills: [ProviderPillView]
    let unavailable: [String]
    let lanes: [LaneView]
    let refreshFailed: Bool
    let lastError: String?

    static func build(report: RawReport?, lastError: String?, fetchedAt: Date?, now: Date = Date()) -> QuotaModel {
        let nowSeconds = now.timeIntervalSince1970
        let rawAccounts = report?.accounts ?? []
        let shortNames = assignShortNames(rawAccounts)
        var accounts: [AccountView] = []
        var pills: [ProviderPillView] = []
        var unavailable: [String] = []
        var allLanes: [(lane: LaneView, score: Double)] = []
        var newestRead: Date?

        for (index, rawAccount) in rawAccounts.enumerated() {
            let shortName = shortNames[index]
            let built = buildAccount(rawAccount, short: shortName, now: now, nowSeconds: nowSeconds)
            accounts.append(built.account)
            if let readDate = built.account.readAt {
                newestRead = newestRead.map { max($0, readDate) } ?? readDate
            }
            if !built.poolPills.isEmpty {
                pills.append(ProviderPillView(label: shortName, pools: built.poolPills, stale: built.account.stale))
            } else {
                unavailable.append(shortName)
            }
            allLanes.append(contentsOf: built.lanes)
        }

        return QuotaModel(
            now: now,
            updatedAt: fetchedAt ?? newestRead,
            accounts: accounts,
            pills: pills,
            unavailable: unavailable,
            lanes: allLanes.sorted { $0.score > $1.score }.map(\.lane),
            refreshFailed: lastError != nil,
            lastError: lastError
        )
    }
}

enum QuotaFormat {
    private static func posixFormatter(_ format: String) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = format
        return formatter
    }

    static func level(pct: Double, awaitingRefresh: Bool = false) -> QuotaLevel {
        if pct <= 0.5 {
            return awaitingRefresh ? .awaiting : .out
        }
        if pct < 20 {
            return .low
        }
        return pct < 50 ? .mid : .ok
    }

    static func timeLeft(_ date: Date?, now: Date) -> String {
        guard let date else {
            return ""
        }
        let minutes = Int(floor(date.timeIntervalSince(now) / 60))
        if minutes <= 0 {
            return "now"
        }
        if minutes >= 1440 {
            return "\(Int((Double(minutes) / 1440.0).rounded()))d"
        }
        return minutes >= 60 ? "\(minutes / 60)h" : "\(minutes)m"
    }

    static func relative(_ date: Date, now: Date) -> String {
        let seconds = date.timeIntervalSince(now)
        if seconds <= 0 {
            return "now"
        }
        let minutes = Int((seconds / 60).rounded())
        if minutes <= 0 {
            return "now"
        }
        if minutes < 60 {
            return "\(minutes)m"
        }
        let hours = minutes / 60
        if hours < 48 {
            return "\(hours)h \(String(format: "%02d", minutes % 60))m"
        }
        return "\(hours / 24)d \(hours % 24)h"
    }

    static func age(since readAt: Date, now: Date) -> String {
        let minutes = max(0, Int(floor(now.timeIntervalSince(readAt) / 60)))
        if minutes < 60 {
            return "\(minutes)m"
        }
        let hours = minutes / 60
        return hours < 48 ? "\(hours)h" : "\(hours / 24)d"
    }

    static func clock(_ date: Date, now: Date) -> String {
        let sameDay = Calendar.current.isDate(date, inSameDayAs: now)
        return posixFormatter(sameDay ? "h:mm a" : "EEE h:mm a").string(from: date)
    }

    static func shortDate(_ date: Date) -> String {
        posixFormatter("MMM d").string(from: date)
    }

    static func durationLabel(_ minutes: UInt32?) -> String {
        guard let minutes, minutes > 0 else {
            return "limit"
        }
        if minutes == 10080 {
            return "wk"
        }
        if minutes % 1440 == 0 {
            return "\(minutes / 1440)d"
        }
        return minutes % 60 == 0 ? "\(minutes / 60)h" : "\(minutes)m"
    }

    static func windowTitle(name: String, minutes: UInt32?) -> String {
        if minutes == 300 || name == "5h" {
            return "5-hour"
        }
        if minutes == 10080 || name == "weekly" {
            return "weekly"
        }
        if minutes == 1440 {
            return "daily"
        }
        if let minutes, minutes > 0, minutes < 1440, minutes % 60 == 0 {
            return "\(minutes / 60)-hour"
        }
        if let minutes, minutes > 1440, minutes % 1440 == 0 {
            return "\(minutes / 1440)-day"
        }
        return name
    }

    static func shortPoolName(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.lowercased().hasPrefix("gemini") {
            return "Gemini"
        }
        if trimmed.range(of: "claude.*gpt", options: [.regularExpression, .caseInsensitive]) != nil {
            return "Claude & GPT"
        }
        return trimmed.replacingOccurrences(of: #"\s+models?$"#, with: "", options: [.regularExpression, .caseInsensitive])
    }
}
