import Foundation

/*
 Derived display rules: short names (CL/CD/C<X>, CX/X<X>, AG/A<X>, KI, OR); levels (resets <= now -> awaitingRefresh, else <=0.5 out,
 <20 low, <50 mid, >=50 ok); unnamed parent pool + named sub-pools; exhausted longer/equal windows block shorter ones; expiring (⏳) in
 last 20% with >=5% left; windows sort shortest first; 5-tier "Where to spend next" pool ranking with redundant sub-pools hidden.
 */

enum BarStyle: String {
    case full, compact, icon
    var next: BarStyle { self == .full ? .compact : (self == .compact ? .icon : .full) }
}

enum QuotaLevel: String { case ok, mid, low, out, awaiting, error }
enum QuotaSymbols { static let skull = "\u{2620}\u{FE0E}"; static let expiring = "\u{23F3}" }

struct CreditView {
    let text: String; let coinText: String; let spokenText: String; let level: QuotaLevel; let usable: Bool
    let resetsAt: Date?; let spentText: String?; let parts: [String]
}
struct GaugeView { let pct: Double; let level: QuotaLevel; let resetsAt: Date?; let exhausted: Bool; let expiring: Bool; let awaitingRefresh: Bool }
struct PoolPillView { let tag: String?; let short: GaugeView?; let weekly: GaugeView?; let credits: CreditView? }
struct ProviderPillView { let label: String; let pools: [PoolPillView]; let stale: Bool }
struct WindowRowView {
    let label: String; let shortLabel: String; let minutes: UInt32?; let pct: Double; let level: QuotaLevel
    let resetsAt: Date?; let exhausted: Bool; let awaitingRefresh: Bool; let blockedBy: String?; let pace: Double?
}
struct AccountView {
    let id: String; let harness: String; let label: String; let short: String; let plan: String?
    let readAt: Date?; let ageText: String?; let problem: String?; let stale: Bool; let headlineLevel: QuotaLevel
    let windows: [WindowRowView]; let credits: CreditView?; let pillCredits: CreditView?; let pillWeeklyReset: Date?; let bankedResets: UInt64?
}
struct LaneView {
    let label: String; let status: String; let surplusPts: Int?; let availableNowPct: Double
    let expiring: Bool; let expiresAt: Date?; let lowRoom: Bool; let blockedUntil: Date?
    let stale: Bool; let awaitingRefresh: Bool; let advice: String
}

struct QuotaModel {
    let now: Date; let updatedAt: Date?; let accounts: [AccountView]; let pills: [ProviderPillView]
    let unavailable: [String]; let lanes: [LaneView]; let refreshFailed: Bool; let lastError: String?

    static func build(report: RawReport?, lastError: String?, fetchedAt: Date?, now: Date = Date()) -> QuotaModel {
        let nowSec = now.timeIntervalSince1970, raws = report?.accounts ?? [], shorts = assignShortNames(raws)
        var accounts: [AccountView] = [], pills: [ProviderPillView] = [], unavailable: [String] = []
        var allLanes: [(lane: LaneView, score: Double)] = []
        var newest: Date?
        for (i, raw) in raws.enumerated() {
            let b = buildAccount(raw, short: shorts[i], now: now, nowSec: nowSec)
            accounts.append(b.account)
            if let r = b.account.readAt, newest == nil || r > newest! { newest = r }
            if !b.poolPills.isEmpty { pills.append(ProviderPillView(label: shorts[i], pools: b.poolPills, stale: b.account.stale)) }
            else { unavailable.append(shorts[i]) }
            allLanes.append(contentsOf: b.lanes)
        }
        return QuotaModel(now: now, updatedAt: fetchedAt ?? newest, accounts: accounts, pills: pills, unavailable: unavailable, lanes: allLanes.sorted { $0.score > $1.score }.map(\.lane), refreshFailed: lastError != nil, lastError: lastError)
    }
}

enum QuotaFormat {
    static func level(pct: Double, awaitingRefresh: Bool = false) -> QuotaLevel {
        pct <= 0.5 ? (awaitingRefresh ? .awaiting : .out) : (pct < 20 ? .low : (pct < 50 ? .mid : .ok))
    }
    static func timeLeft(_ date: Date?, now: Date) -> String {
        guard let date else { return "" }
        let mins = Int(floor(date.timeIntervalSince(now) / 60))
        if mins <= 0 { return "now" }
        return mins >= 1440 ? "\(Int((Double(mins) / 1440.0).rounded()))d" : (mins >= 60 ? "\(mins / 60)h" : "\(mins)m")
    }
    static func relative(_ date: Date, now: Date) -> String {
        let secs = date.timeIntervalSince(now)
        if secs <= 0 { return "now" }
        let mins = Int((secs / 60).rounded())
        if mins <= 0 { return "now" }
        if mins < 60 { return "\(mins)m" }
        let h = mins / 60
        return h < 48 ? "\(h)h \(String(format: "%02d", mins % 60))m" : "\(h / 24)d \(h % 24)h"
    }
    static func age(since readAt: Date, now: Date) -> String {
        let mins = max(0, Int(floor(now.timeIntervalSince(readAt) / 60)))
        if mins < 60 { return "\(mins)m" }
        let h = mins / 60
        return h < 48 ? "\(h)h" : "\(h / 24)d"
    }
    static func clock(_ date: Date, now: Date) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = Calendar.current.isDate(date, inSameDayAs: now) ? "h:mm a" : "EEE h:mm a"
        return f.string(from: date)
    }
    static func shortDate(_ date: Date) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "MMM d"; return f.string(from: date)
    }
    static func durationLabel(_ mins: UInt32?) -> String {
        guard let mins, mins > 0 else { return "limit" }
        return mins == 10080 ? "wk" : (mins % 1440 == 0 ? "\(mins / 1440)d" : (mins % 60 == 0 ? "\(mins / 60)h" : "\(mins)m"))
    }
    static func windowTitle(name: String, minutes: UInt32?) -> String {
        if minutes == 300 || name == "5h" { return "5-hour" }
        if minutes == 10080 || name == "weekly" { return "weekly" }
        if minutes == 1440 { return "daily" }
        if let m = minutes, m > 0, m < 1440, m % 60 == 0 { return "\(m / 60)-hour" }
        if let m = minutes, m > 1440, m % 1440 == 0 { return "\(m / 1440)-day" }
        return name
    }
    static func shortPoolName(_ raw: String) -> String {
        let t = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if t.lowercased().hasPrefix("gemini") { return "Gemini" }
        if t.range(of: "claude.*gpt", options: [.regularExpression, .caseInsensitive]) != nil { return "Claude & GPT" }
        return t.replacingOccurrences(of: #"\s+models?$"#, with: "", options: [.regularExpression, .caseInsensitive])
    }
}

private func profileSuffix(name: String, prefix: String, path: String, dot: String) -> String? {
    if name.hasPrefix(prefix + " ") {
        let rest = name.dropFirst(prefix.count + 1).trimmingCharacters(in: .whitespaces)
        if !rest.isEmpty { return rest }
    }
    let last = URL(fileURLWithPath: path).lastPathComponent
    return (last.hasPrefix(dot) && last.count > dot.count) ? String(last.dropFirst(dot.count)) : nil
}

private func assignShortNames(_ accounts: [RawAccount]) -> [String] {
    let claudeCount = accounts.filter { $0.harness == "claude-code" }.count
    var used = Set<String>()
    return accounts.map { acc in
        let base: String
        switch acc.harness {
        case "claude-code":
            base = profileSuffix(name: acc.name, prefix: "Claude Code", path: acc.account, dot: ".claude-").map { "C" + String($0.prefix(1)).uppercased() } ?? (claudeCount > 1 ? "CD" : "CL")
        case "codex":
            base = profileSuffix(name: acc.name, prefix: "Codex", path: acc.account, dot: ".codex-").map { "X" + String($0.prefix(1)).uppercased() } ?? "CX"
        case "antigravity":
            base = profileSuffix(name: acc.name, prefix: "Antigravity", path: acc.account, dot: ".antigravity-").map { "A" + String($0.prefix(1)).uppercased() } ?? "AG"
        case "kiro": base = "KI"
        case "opencode": base = acc.name.lowercased().contains("openrouter") ? "OR" : "OC"
        default:
            let alnum = acc.name.uppercased().filter { $0.isLetter || $0.isNumber }
            base = alnum.count >= 2 ? String(alnum.prefix(2)) : "AI"
        }
        var c = base, n = 2
        while used.contains(c) { c = "\(base)\(n)"; n += 1 }
        used.insert(c); return c
    }
}

private func formatMoney(_ val: Double, currency: String?) -> String {
    if currency == "USD" {
        if val > 0 && val < 0.01 { return "<$0.01" }
        let fmt = NumberFormatter(); fmt.locale = Locale(identifier: "en_US"); fmt.numberStyle = .currency; fmt.currencyCode = "USD"; fmt.currencySymbol = "$"
        return fmt.string(from: NSNumber(value: val)) ?? String(format: "$%.2f", val)
    }
    return currency.map { String(format: "%.2f %@", val, $0) } ?? String(format: "%.2f cr", val)
}

private func formatCredits(_ raw: RawCredits?, now: Date) -> CreditView? {
    guard let raw, raw.unlimited || raw.left != nil else { return nil }
    let bal = raw.left ?? 0; if !raw.unlimited && !bal.isFinite { return nil }
    let usable = raw.unlimited || bal > 0, fmt = NumberFormatter(); fmt.locale = Locale(identifier: "en_US")
    let text: String
    if raw.unlimited { text = "∞ cr" } else if raw.currency == "USD" { text = formatMoney(bal, currency: "USD") } else if bal > 0 && bal < 0.01 { text = "<0.01 cr" }
    else { let tr = floor(bal * 100) / 100; fmt.numberStyle = .decimal; fmt.minimumFractionDigits = 0; fmt.maximumFractionDigits = 2; text = (fmt.string(from: NSNumber(value: tr)) ?? String(format: "%.2f", tr)) + " cr" }
    let sm = (raw.spent_month != nil && raw.spent_month!.isFinite && raw.spent_month! >= 0) ? "\(formatMoney(raw.spent_month!, currency: raw.currency)) this month" : nil
    let st = (raw.spent != nil && raw.spent!.isFinite && raw.spent! >= 0) ? "\(formatMoney(raw.spent!, currency: raw.currency)) total" : nil
    let spentBits = [sm, st].compactMap { $0 }
    let parts = (raw.parts ?? []).filter { $0.left.isFinite && $0.left > 0 }.map { p -> String in
        let amt = raw.currency == "USD" ? String(format: "$%.2f left", p.left) : (raw.currency.map { String(format: "%.2f %@ left", p.left, $0) } ?? String(format: "%.2f left", p.left))
        let exp = p.expires.map { ts -> String in let s = Int(Date(timeIntervalSince1970: TimeInterval(ts)).timeIntervalSince(now)); return s <= 0 ? " · expired" : " · expires in " + (s >= 86400 ? "\(s / 86400)d" : (s >= 3600 ? "\(s / 3600)h" : (s >= 60 ? "\(s / 60)m" : "\(s)s"))) } ?? ""
        return "\(p.name): \(amt)\(exp)"
    }
    return CreditView(text: text, coinText: text.replacingOccurrences(of: " cr", with: " 🪙"), spokenText: text.replacingOccurrences(of: " cr", with: " credits"), level: usable ? .ok : .out, usable: usable, resetsAt: raw.resets.map { Date(timeIntervalSince1970: TimeInterval($0)) }, spentText: spentBits.isEmpty ? nil : spentBits.joined(separator: " · "), parts: parts)
}

private struct PrepWin {
    let poolName: String?; let name: String; let minutes: UInt32?; let pct: Double
    let resetsAt: Date?; let awaitingRefresh: Bool; let exhausted: Bool; let expiring: Bool; let pace: Double?
}

private func buildAccount(_ raw: RawAccount, short: String, now: Date, nowSec: TimeInterval) -> (account: AccountView, poolPills: [PoolPillView], lanes: [(lane: LaneView, score: Double)]) {
    let readAt = raw.read.map { Date(timeIntervalSince1970: TimeInterval($0)) }, stale = raw.problem != nil
    let oldFailed = stale && readAt != nil && now.timeIntervalSince(readAt!) > 3600
    let credits = formatCredits(raw.credits, now: now), isBalance = raw.harness == "kiro" || raw.harness == "opencode"
    let orderedPools = raw.pools.enumerated().sorted { ($0.element.name == nil) != ($1.element.name == nil) ? $0.element.name == nil : $0.offset < $1.offset }
    let hasParent = orderedPools.contains { $0.element.name == nil && !$0.element.windows.isEmpty }

    var poolWindows: [[PrepWin]] = []
    for entry in orderedPools {
        let sorted = entry.element.windows.sorted { ($0.minutes ?? .max) < ($1.minutes ?? .max) }
        let verified = !oldFailed && !sorted.contains { $0.resets != nil && Double($0.resets!) <= nowSec }
        let prep = sorted.map { w -> PrepWin in
            let pct = min(100, max(0, w.left)), awaiting = w.resets != nil && Double(w.resets!) <= nowSec, exh = pct <= 0.5 && !awaiting
            let exp = verified && !exh && !awaiting && (w.minutes ?? 0) >= 1440 && pct >= 5 && w.resets != nil && Double(w.resets!) - nowSec > 0 && Double(w.resets!) - nowSec <= Double(w.minutes!) * 12.0
            let pace: Double? = w.pace ?? ((w.minutes ?? 0) >= 1440 && w.resets != nil && raw.read != nil ? { let d = Double(w.minutes!) * 60.0; return pct - (min(d, max(0, Double(w.resets!) - Double(raw.read!))) / d * 100.0) }() : nil)
            return PrepWin(poolName: entry.element.name, name: w.name, minutes: w.minutes, pct: pct, resetsAt: awaiting ? nil : w.resets.map { Date(timeIntervalSince1970: TimeInterval($0)) }, awaitingRefresh: awaiting, exhausted: exh, expiring: exp, pace: pace)
        }
        if !prep.isEmpty { poolWindows.append(prep) }
    }

    let indepIdx = hasParent ? poolWindows.indices.filter { poolWindows[$0].first?.poolName == nil } : Array(poolWindows.indices)
    let parentWins = hasParent ? (poolWindows.first { $0.first?.poolName == nil } ?? []) : []
    var windowRows: [WindowRowView] = []
    for pWins in poolWindows {
        let pName = pWins.first?.poolName, prefix = pName.map { QuotaFormat.shortPoolName($0) + " " } ?? ""
        for w in pWins {
            let blocker = pWins.first { ($0.minutes ?? 0) > (w.minutes ?? 0) && $0.exhausted } ?? ((pName != nil && hasParent) ? parentWins.first { ($0.minutes ?? 0) >= (w.minutes ?? 0) && $0.exhausted } : nil)
            let blockedBy = blocker.map { QuotaFormat.durationLabel($0.minutes) }
            let full = prefix + QuotaFormat.windowTitle(name: w.name, minutes: w.minutes)
            let shortL = full.replacingOccurrences(of: "5-hour", with: "5h").replacingOccurrences(of: "weekly", with: "wk")
            windowRows.append(WindowRowView(label: full, shortLabel: shortL, minutes: w.minutes, pct: w.pct, level: (w.exhausted || blockedBy != nil) ? .out : QuotaFormat.level(pct: w.pct, awaitingRefresh: w.awaitingRefresh), resetsAt: w.resetsAt, exhausted: w.exhausted, awaitingRefresh: w.awaitingRefresh, blockedBy: blockedBy, pace: w.pace))
        }
    }

    var poolPills: [PoolPillView] = [], pillCredits: CreditView?, pillWeeklyReset: Date?
    if isBalance {
        if let credits { poolPills.append(PoolPillView(tag: nil, short: nil, weekly: nil, credits: credits)); pillCredits = credits }
    } else {
        let toG = { (w: PrepWin) in GaugeView(pct: w.pct, level: QuotaFormat.level(pct: w.pct, awaitingRefresh: w.awaitingRefresh), resetsAt: w.resetsAt, exhausted: w.exhausted, expiring: w.expiring, awaitingRefresh: w.awaitingRefresh) }
        for idx in indepIdx {
            let ws = poolWindows[idx], pName = ws.first?.poolName
            let longW = ws.filter { ($0.minutes ?? 0) >= 1440 }.min { $0.pct < $1.pct }
            let tag = indepIdx.count > 1 ? pName.map { String(QuotaFormat.shortPoolName($0).prefix(1)).uppercased() } : nil
            let useCr = (raw.harness == "codex" && pName == nil && longW?.exhausted == true) ? credits : nil
            if let useCr { pillCredits = useCr; pillWeeklyReset = longW?.resetsAt }
            poolPills.append(PoolPillView(tag: tag, short: ws.first { ($0.minutes ?? .max) < 1440 }.map(toG), weekly: longW.map(toG), credits: useCr))
        }
    }

    let headline: QuotaLevel = isBalance ? (credits?.level ?? .error) : (pillCredits?.level ?? (indepIdx.isEmpty ? .error : {
        let best = indepIdx.map { poolWindows[$0].map(\.pct).min() ?? 100 }.max() ?? -1
        return best < 0 ? .error : QuotaFormat.level(pct: best, awaitingRefresh: indepIdx.allSatisfy { poolWindows[$0].allSatisfy(\.awaitingRefresh) })
    }()))
    let lanes = isBalance ? [] : buildLanes(raw: raw, poolWindows: poolWindows, hasParent: hasParent, parentWins: parentWins, credits: credits, stale: stale, oldFailed: oldFailed, now: now)
    let banked = (raw.banked_resets ?? 0) > 0 ? raw.banked_resets : nil
    return (AccountView(id: "\(raw.harness):\(raw.account)", harness: raw.harness, label: raw.name, short: short, plan: raw.plan, readAt: readAt, ageText: readAt.map { QuotaFormat.age(since: $0, now: now) }, problem: raw.problem, stale: stale, headlineLevel: headline, windows: windowRows, credits: credits, pillCredits: pillCredits, pillWeeklyReset: pillWeeklyReset, bankedResets: banked), poolPills, lanes)
}

private func buildLanes(raw: RawAccount, poolWindows: [[PrepWin]], hasParent: Bool, parentWins: [PrepWin], credits: CreditView?, stale: Bool, oldFailed: Bool, now: Date) -> [(lane: LaneView, score: Double)] {
    if poolWindows.isEmpty {
        return [(LaneView(label: raw.name, status: "error", surplusPts: nil, availableNowPct: 0, expiring: false, expiresAt: nil, lowRoom: false, blockedUntil: nil, stale: stale, awaitingRefresh: false, advice: "no data" + (raw.problem.map { ": \($0)" } ?? "")), -2000)]
    }
    var built: [(isSub: Bool, lane: LaneView, score: Double)] = []
    for ws in poolWindows {
        let pName = ws.first?.poolName, isSub = hasParent && pName != nil, eff = isSub ? (parentWins + ws) : ws
        let avail = eff.map(\.pct).min() ?? 0, exh = eff.filter(\.exhausted), blockedUntil = exh.compactMap(\.resetsAt).max()
        let long = eff.filter { ($0.minutes ?? 0) >= 1440 }, pace = long.compactMap(\.pace).min(), surplus = pace ?? 0, pts = pace.map { Int($0.rounded()) }
        let awaiting = eff.contains(where: \.awaitingRefresh), unverified = awaiting || oldFailed
        let useCr = (!exh.isEmpty && raw.harness == "codex" && pName == nil && credits?.usable == true) ? credits : nil
        let status = useCr != nil ? "credits" : (!exh.isEmpty ? "blocked" : "available")
        let expWin = (status == "available" && !unverified) ? long.filter(\.expiring).min { ($0.resetsAt ?? .distantFuture) < ($1.resetsAt ?? .distantFuture) } : nil
        let lowRoom = status == "available" && avail < 10
        let score: Double
        if status == "blocked" { score = -1000 - (blockedUntil.map { $0.timeIntervalSince(now) / 3600.0 } ?? 999) }
        else if status == "credits" { score = -250 }
        else if lowRoom { score = -500 + min(surplus, avail) }
        else if unverified { score = -150 + min(100, max(-90, min(surplus, avail))) * 0.4 }
        else if let exp = expWin, let r = exp.resetsAt { score = 1000 + min(exp.pct, long.map(\.pct).min() ?? avail) / max(0.25, r.timeIntervalSince(now) / 3600.0) }
        else { score = min(surplus, avail) }
        let label = pName.map { "\(raw.name) · \(QuotaFormat.shortPoolName($0))" } ?? ((poolWindows.count > 1 && hasParent) ? "\(raw.name) · all" : raw.name)
        let advice: String
        if awaiting { advice = "rollover due; refresh to confirm remaining quota" }
        else if status == "blocked" { advice = blockedUntil.map { "out until \(QuotaFormat.clock($0, now: now)) (in \(QuotaFormat.relative($0, now: now)))" } ?? "out (reset time unknown)" }
        else if let cr = useCr { advice = "on credits: \(cr.text) left" }
        else if let exp = expWin, let r = exp.resetsAt { advice = "use it or lose it: \(Int(floor(exp.pct)))% left until \(QuotaFormat.clock(r, now: now))" }
        else if lowRoom { advice = "only \(Int(floor(avail)))% usable now: small tasks only" }
        else if let pts { advice = pts >= 15 ? "under-used, spend freely" : (pts <= -10 ? "using faster than even pace" : "on pace") }
        else { advice = "available" }
        built.append((isSub, LaneView(label: label, status: status, surplusPts: status == "available" ? pts : nil, availableNowPct: avail, expiring: expWin != nil, expiresAt: expWin?.resetsAt, lowRoom: lowRoom, blockedUntil: blockedUntil, stale: stale || unverified, awaitingRefresh: awaiting, advice: advice), score))
    }
    if let par = built.first(where: { !$0.isSub }) {
        built.removeAll { $0.isSub && $0.lane.status == par.lane.status && abs($0.score - par.score) < 1 && abs($0.lane.availableNowPct - par.lane.availableNowPct) < 1 }
        if built.count == 1, built[0].lane.label.hasSuffix(" · all") {
            let o = built[0].lane, tr = String(o.label.dropLast(" · all".count))
            return [(LaneView(label: tr, status: o.status, surplusPts: o.surplusPts, availableNowPct: o.availableNowPct, expiring: o.expiring, expiresAt: o.expiresAt, lowRoom: o.lowRoom, blockedUntil: o.blockedUntil, stale: o.stale, awaitingRefresh: o.awaitingRefresh, advice: o.advice), built[0].score)]
        }
    }
    return built.map { ($0.lane, $0.score) }
}
