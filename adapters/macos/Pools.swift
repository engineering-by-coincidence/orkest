import Foundation

// Pool normalization, window blocking, provider bar pills and account headline levels.

struct PreparedWindow {
    let poolName: String?
    let name: String
    let minutes: UInt32?
    let pct: Double
    let resetsAt: Date?
    let awaitingRefresh: Bool
    let exhausted: Bool
    let expiring: Bool
    let pace: Double?
}

struct AccountBuild {
    let account: AccountView
    let poolPills: [PoolPillView]
    let lanes: [(lane: LaneView, score: Double)]
}

func buildAccount(_ raw: RawAccount, short: String, now: Date, nowSeconds: TimeInterval) -> AccountBuild {
    let readAt = raw.read.map { Date(timeIntervalSince1970: TimeInterval($0)) }
    let stale = raw.problem != nil
    let oldFailed = stale && (readAt.map { now.timeIntervalSince($0) > 3600 } ?? false)
    let credits = formatCredits(raw.credits, now: now)
    let isBalance = raw.harness == "kiro" || raw.harness == "opencode"

    let orderedPools = raw.pools.enumerated().sorted { first, second in
        if (first.element.name == nil) != (second.element.name == nil) {
            return first.element.name == nil
        }
        return first.offset < second.offset
    }
    let hasParent = orderedPools.contains { $0.element.name == nil && !$0.element.windows.isEmpty }
    let sortedPools = orderedPools.map(\.element)
    let poolWindows = preparePoolWindows(pools: sortedPools, rawRead: raw.read, oldFailed: oldFailed, nowSeconds: nowSeconds)
    let independentIndices = hasParent
        ? poolWindows.indices.filter { poolWindows[$0].first?.poolName == nil }
        : Array(poolWindows.indices)
    let parentWindows = hasParent ? (poolWindows.first { $0.first?.poolName == nil } ?? []) : []

    let windowRows = buildWindowRows(poolWindows: poolWindows, hasParent: hasParent, parentWindows: parentWindows)
    let pillsResult = buildPoolPills(
        harness: raw.harness,
        isBalance: isBalance,
        credits: credits,
        poolWindows: poolWindows,
        independentIndices: independentIndices
    )
    let headline = computeHeadlineLevel(
        isBalance: isBalance,
        credits: credits,
        pillCredits: pillsResult.pillCredits,
        poolWindows: poolWindows,
        independentIndices: independentIndices
    )
    let lanes = isBalance
        ? []
        : buildLanes(
            raw: raw,
            poolWindows: poolWindows,
            hasParent: hasParent,
            parentWindows: parentWindows,
            credits: credits,
            stale: stale,
            oldFailed: oldFailed,
            now: now
        )

    let account = AccountView(
        id: "\(raw.harness):\(raw.account)",
        harness: raw.harness,
        label: raw.name,
        short: short,
        plan: raw.plan,
        readAt: readAt,
        ageText: readAt.map { QuotaFormat.age(since: $0, now: now) },
        problem: raw.problem,
        stale: stale,
        headlineLevel: headline,
        windows: windowRows,
        credits: credits,
        pillCredits: pillsResult.pillCredits,
        pillWeeklyReset: pillsResult.pillWeeklyReset,
        bankedResets: (raw.banked_resets ?? 0) > 0 ? raw.banked_resets : nil
    )
    return AccountBuild(account: account, poolPills: pillsResult.pills, lanes: lanes)
}

private func preparePoolWindows(pools: [RawPool], rawRead: UInt64?, oldFailed: Bool, nowSeconds: TimeInterval) -> [[PreparedWindow]] {
    var result: [[PreparedWindow]] = []
    for pool in pools {
        let sorted = pool.windows.sorted { ($0.minutes ?? .max) < ($1.minutes ?? .max) }
        let verified = !oldFailed && !sorted.contains { $0.resets.map { Double($0) <= nowSeconds } ?? false }

        let prepared = sorted.map { window -> PreparedWindow in
            let pct = min(100, max(0, window.left))
            let awaiting = window.resets.map { Double($0) <= nowSeconds } ?? false
            let exhausted = pct <= 0.5 && !awaiting

            var expiring = false
            if verified, !exhausted, !awaiting,
               let minutes = window.minutes, minutes >= 1440, pct >= 5, let resets = window.resets {
                let remainingSeconds = Double(resets) - nowSeconds
                expiring = remainingSeconds > 0 && remainingSeconds <= Double(minutes) * 12.0
            }

            let pace: Double?
            if let reportedPace = window.pace {
                pace = reportedPace
            } else if let minutes = window.minutes, minutes >= 1440, let resets = window.resets, let read = rawRead {
                let duration = Double(minutes) * 60.0
                pace = pct - (min(duration, max(0, Double(resets) - Double(read))) / duration * 100.0)
            } else {
                pace = nil
            }

            return PreparedWindow(
                poolName: pool.name,
                name: window.name,
                minutes: window.minutes,
                pct: pct,
                resetsAt: awaiting ? nil : window.resets.map { Date(timeIntervalSince1970: TimeInterval($0)) },
                awaitingRefresh: awaiting,
                exhausted: exhausted,
                expiring: expiring,
                pace: pace
            )
        }
        if !prepared.isEmpty {
            result.append(prepared)
        }
    }
    return result
}

private func buildWindowRows(poolWindows: [[PreparedWindow]], hasParent: Bool, parentWindows: [PreparedWindow]) -> [WindowRowView] {
    var rows: [WindowRowView] = []
    for windows in poolWindows {
        let poolName = windows.first?.poolName
        let prefix = poolName.map { QuotaFormat.shortPoolName($0) + " " } ?? ""
        for window in windows {
            let ownBlocker = windows.first { ($0.minutes ?? 0) > (window.minutes ?? 0) && $0.exhausted }
            let parentBlocker = (poolName != nil && hasParent)
                ? parentWindows.first { ($0.minutes ?? 0) >= (window.minutes ?? 0) && $0.exhausted }
                : nil
            let blockedBy = (ownBlocker ?? parentBlocker).map { QuotaFormat.durationLabel($0.minutes) }
            let fullLabel = prefix + QuotaFormat.windowTitle(name: window.name, minutes: window.minutes)
            let shortLabel = fullLabel.replacingOccurrences(of: "5-hour", with: "5h").replacingOccurrences(of: "weekly", with: "wk")
            let isOut = window.exhausted || blockedBy != nil
            rows.append(
                WindowRowView(
                    label: fullLabel,
                    shortLabel: shortLabel,
                    minutes: window.minutes,
                    pct: window.pct,
                    level: isOut ? .out : QuotaFormat.level(pct: window.pct, awaitingRefresh: window.awaitingRefresh),
                    resetsAt: window.resetsAt,
                    exhausted: window.exhausted,
                    awaitingRefresh: window.awaitingRefresh,
                    blockedBy: blockedBy,
                    pace: window.pace
                )
            )
        }
    }
    return rows
}

private func buildPoolPills(
    harness: String,
    isBalance: Bool,
    credits: CreditView?,
    poolWindows: [[PreparedWindow]],
    independentIndices: [Int]
) -> (pills: [PoolPillView], pillCredits: CreditView?, pillWeeklyReset: Date?) {
    if isBalance {
        guard let credits else {
            return ([], nil, nil)
        }
        return ([PoolPillView(tag: nil, short: nil, weekly: nil, credits: credits)], credits, nil)
    }

    var pills: [PoolPillView] = []
    var pillCredits: CreditView?
    var pillWeeklyReset: Date?

    for index in independentIndices {
        let windows = poolWindows[index]
        let poolName = windows.first?.poolName
        let longWindow = windows.filter { ($0.minutes ?? 0) >= 1440 }.min { $0.pct < $1.pct }
        let shortWindow = windows.first { ($0.minutes ?? .max) < 1440 }
        let tag = (independentIndices.count > 1)
            ? poolName.map { String(QuotaFormat.shortPoolName($0).prefix(1)).uppercased() }
            : nil
        let activeCredits = (harness == "codex" && poolName == nil && longWindow?.exhausted == true) ? credits : nil
        if let activeCredits {
            pillCredits = activeCredits
            pillWeeklyReset = longWindow?.resetsAt
        }
        let pill = PoolPillView(tag: tag, short: shortWindow.map(makeGauge), weekly: longWindow.map(makeGauge), credits: activeCredits)
        pills.append(pill)
    }
    return (pills, pillCredits, pillWeeklyReset)
}

private func makeGauge(_ window: PreparedWindow) -> GaugeView {
    GaugeView(
        pct: window.pct,
        level: QuotaFormat.level(pct: window.pct, awaitingRefresh: window.awaitingRefresh),
        resetsAt: window.resetsAt,
        exhausted: window.exhausted,
        expiring: window.expiring,
        awaitingRefresh: window.awaitingRefresh
    )
}

private func computeHeadlineLevel(
    isBalance: Bool,
    credits: CreditView?,
    pillCredits: CreditView?,
    poolWindows: [[PreparedWindow]],
    independentIndices: [Int]
) -> QuotaLevel {
    if isBalance {
        return credits?.level ?? .error
    }
    if let pillCredits {
        return pillCredits.level
    }
    let best = independentIndices.map { poolWindows[$0].map(\.pct).min() ?? 100 }.max() ?? -1
    if independentIndices.isEmpty || best < 0 {
        return .error
    }
    let allAwaiting = independentIndices.allSatisfy { poolWindows[$0].allSatisfy(\.awaitingRefresh) }
    return QuotaFormat.level(pct: best, awaitingRefresh: allAwaiting)
}
