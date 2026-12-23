import Foundation

// "Where to spend next" 5-tier pool lane ranking and human-readable spend advice.

func buildLanes(
    raw: RawAccount,
    poolWindows: [[PreparedWindow]],
    hasParent: Bool,
    parentWindows: [PreparedWindow],
    credits: CreditView?,
    stale: Bool,
    oldFailed: Bool,
    now: Date
) -> [(lane: LaneView, score: Double)] {
    if poolWindows.isEmpty {
        let problemSuffix = raw.problem.map { ": \($0)" } ?? ""
        let errorLane = LaneView(
            label: raw.name,
            status: "error",
            surplusPts: nil,
            availableNowPct: 0,
            expiring: false,
            expiresAt: nil,
            lowRoom: false,
            blockedUntil: nil,
            stale: stale,
            awaitingRefresh: false,
            advice: "no data" + problemSuffix
        )
        return [(errorLane, -2000)]
    }

    var built: [(isSubPool: Bool, lane: LaneView, score: Double)] = []
    for windows in poolWindows {
        let poolName = windows.first?.poolName
        let isSubPool = hasParent && poolName != nil
        let effective = isSubPool ? (parentWindows + windows) : windows
        let availableNow = effective.map(\.pct).min() ?? 0
        let exhaustedWindows = effective.filter(\.exhausted)
        let blockedUntil = exhaustedWindows.compactMap(\.resetsAt).max()
        let longWindows = effective.filter { ($0.minutes ?? 0) >= 1440 }
        let bindingPace = longWindows.compactMap(\.pace).min()
        let surplus = bindingPace ?? 0
        let surplusPoints = bindingPace.map { Int($0.rounded()) }
        let awaiting = effective.contains(where: \.awaitingRefresh)
        let unverified = awaiting || oldFailed

        let useCredits = !exhaustedWindows.isEmpty && raw.harness == "codex" && poolName == nil && credits?.usable == true
        let activeCredits = useCredits ? credits : nil

        let status: String
        if activeCredits != nil {
            status = "credits"
        } else if !exhaustedWindows.isEmpty {
            status = "blocked"
        } else {
            status = "available"
        }

        let expiringWindow = (status == "available" && !unverified)
            ? longWindows.filter(\.expiring).min { ($0.resetsAt ?? .distantFuture) < ($1.resetsAt ?? .distantFuture) }
            : nil
        let lowRoom = status == "available" && availableNow < 10

        func computeScore() -> Double {
            if status == "blocked" {
                return -1000 - (blockedUntil.map { $0.timeIntervalSince(now) / 3600.0 } ?? 999)
            }
            if status == "credits" {
                return -250
            }
            if lowRoom {
                return -500 + min(surplus, availableNow)
            }
            if unverified {
                return -150 + min(100, max(-90, min(surplus, availableNow))) * 0.4
            }
            if let expiring = expiringWindow, let resetDate = expiring.resetsAt {
                let longRemaining = longWindows.map(\.pct).min() ?? availableNow
                return 1000 + min(expiring.pct, longRemaining) / max(0.25, resetDate.timeIntervalSince(now) / 3600.0)
            }
            return min(surplus, availableNow)
        }

        func computeAdvice() -> String {
            if awaiting {
                return "rollover due; refresh to confirm remaining quota"
            }
            if status == "blocked" {
                guard let blockedUntil else {
                    return "out (reset time unknown)"
                }
                return "out until \(QuotaFormat.clock(blockedUntil, now: now)) (in \(QuotaFormat.relative(blockedUntil, now: now)))"
            }
            if let activeCredits {
                return "on credits: \(activeCredits.text) left"
            }
            if let expiring = expiringWindow, let resetDate = expiring.resetsAt {
                return "use it or lose it: \(Int(floor(expiring.pct)))% left until \(QuotaFormat.clock(resetDate, now: now))"
            }
            if lowRoom {
                return "only \(Int(floor(availableNow)))% usable now: small tasks only"
            }
            if let points = surplusPoints {
                if points >= 15 {
                    return "under-used, spend freely"
                }
                return points <= -10 ? "using faster than even pace" : "on pace"
            }
            return "available"
        }

        let label: String
        if let poolName {
            label = "\(raw.name) · \(QuotaFormat.shortPoolName(poolName))"
        } else {
            label = (poolWindows.count > 1 && hasParent) ? "\(raw.name) · all" : raw.name
        }

        let score = computeScore()
        let lane = LaneView(
            label: label,
            status: status,
            surplusPts: status == "available" ? surplusPoints : nil,
            availableNowPct: availableNow,
            expiring: expiringWindow != nil,
            expiresAt: expiringWindow?.resetsAt,
            lowRoom: lowRoom,
            blockedUntil: blockedUntil,
            stale: stale || unverified,
            awaitingRefresh: awaiting,
            advice: computeAdvice()
        )
        built.append((isSubPool, lane, score))
    }

    if let parent = built.first(where: { !$0.isSubPool }) {
        built.removeAll { candidate in
            candidate.isSubPool
                && candidate.lane.status == parent.lane.status
                && abs(candidate.score - parent.score) < 1
                && abs(candidate.lane.availableNowPct - parent.lane.availableNowPct) < 1
        }
        if built.count == 1, built[0].lane.label.hasSuffix(" · all") {
            var sole = built[0].lane
            sole.label = String(sole.label.dropLast(" · all".count))
            return [(sole, built[0].score)]
        }
    }

    return built.map { ($0.lane, $0.score) }
}
