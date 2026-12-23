import AppKit

// Expandable menu rows and dropdown menu construction for `ork quota --json`.

final class DisclosureRow: NSView {
    static let height: CGFloat = 22
    private static let arrowX: CGFloat = 9
    private static let textX: CGFloat = 22

    var expanded: Bool {
        didSet { needsDisplay = true }
    }

    var label: NSAttributedString {
        didSet { needsDisplay = true }
    }

    private let onToggle: () -> Void

    init(label: NSAttributedString, expanded: Bool, width: CGFloat, onToggle: @escaping () -> Void) {
        self.label = label
        self.expanded = expanded
        self.onToggle = onToggle
        let frame = NSRect(x: 0, y: 0, width: DisclosureRow.textX + width + 16, height: DisclosureRow.height)
        super.init(frame: frame)
        autoresizingMask = [.width]
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    static func width(of text: NSAttributedString) -> CGFloat {
        ceil(text.size().width)
    }

    override func mouseUp(with event: NSEvent) {
        onToggle()
    }

    override func draw(_ dirtyRect: NSRect) {
        let isHighlighted = enclosingMenuItem?.isHighlighted == true
        if isHighlighted {
            NSColor.selectedContentBackgroundColor.setFill()
            NSBezierPath(roundedRect: bounds.insetBy(dx: 5, dy: 0), xRadius: 4, yRadius: 4).fill()
        }
        let text = NSMutableAttributedString(attributedString: label)
        let font = text.length > 0 ? (text.attribute(.font, at: 0, effectiveRange: nil) as? NSFont) : nil
        let arrowAttributes: [NSAttributedString.Key: Any] = [
            .font: font ?? NSFont.menuFont(ofSize: 12),
            .foregroundColor: NSColor.secondaryLabelColor,
        ]
        let arrow = NSMutableAttributedString(string: expanded ? "▾" : "▸", attributes: arrowAttributes)
        if isHighlighted {
            for attributed in [text, arrow] {
                let fullRange = NSRange(location: 0, length: attributed.length)
                attributed.addAttribute(.foregroundColor, value: NSColor.selectedMenuItemTextColor, range: fullRange)
            }
        }
        let baselineY = (bounds.height - text.size().height) / 2
        arrow.draw(at: NSPoint(x: DisclosureRow.arrowX, y: baselineY))
        text.draw(at: NSPoint(x: DisclosureRow.textX, y: baselineY))
    }

    override func isAccessibilityElement() -> Bool {
        true
    }

    override func accessibilityRole() -> NSAccessibility.Role? {
        .disclosureTriangle
    }

    override func accessibilityLabel() -> String? {
        label.string
    }

    override func accessibilityValue() -> Any? {
        expanded ? 1 : 0
    }

    override func accessibilityPerformPress() -> Bool {
        onToggle()
        return true
    }
}

struct MenuActions {
    weak var target: AnyObject?
    let noop: Selector
    let selectStyle: Selector
    let toggleHideHerdr: Selector
    let refreshNow: Selector
    let quit: Selector
    let onToggleSection: (String) -> Void
}

final class MenuController {
    private struct Section {
        let row: DisclosureRow
        let item: NSMenuItem
        let label: NSAttributedString
        let summary: NSAttributedString
        let children: [NSMenuItem]
    }

    private let mono = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
    private let monoBold = NSFont.monospacedSystemFont(ofSize: 12, weight: .semibold)
    private var sections: [String: Section] = [:]

    func accountSummary(_ account: AccountView, now: Date) -> NSAttributedString {
        let summary = NSMutableAttributedString()
        if account.problem != nil {
            summary.append(styled("⚠ ", mono, .systemRed))
        }
        if let credits = account.pillCredits {
            summary.append(styled(credits.coinText + " left", mono, QuotaColors.color(for: credits.level)))
            if let weeklyReset = account.pillWeeklyReset {
                let left = QuotaFormat.timeLeft(weeklyReset, now: now)
                if !left.isEmpty {
                    summary.append(styled(" · wk back in \(left)", mono, .secondaryLabelColor))
                }
            }
            return summary
        }
        for (index, window) in account.windows.enumerated() {
            if index > 0 {
                summary.append(styled(" · ", mono, .tertiaryLabelColor))
            }
            let isDead = window.exhausted || window.blockedBy != nil
            summary.append(styled(window.shortLabel + " ", mono, .secondaryLabelColor))
            let valueText = isDead ? QuotaSymbols.skull : "\(Int(window.pct.rounded(.down)))%"
            summary.append(styled(valueText, mono, QuotaColors.color(for: isDead ? .out : window.level)))
        }
        if account.windows.isEmpty, let problem = account.problem {
            summary.append(styled(String(problem.prefix(60)), mono, .systemRed))
        }
        return summary
    }

    func rebuild(
        menu: NSMenu,
        model: QuotaModel,
        loaded: Bool,
        refreshing: Bool,
        barStyle: BarStyle,
        hideWhenHerdrActive: Bool,
        collapsed: Set<String>,
        actions: MenuActions
    ) {
        menu.removeAllItems()
        sections = [:]

        let status: String
        if refreshing {
            status = "Refreshing…"
        } else if loaded, let updatedAt = model.updatedAt {
            status = "Updated \(QuotaFormat.clock(updatedAt, now: model.now))"
        } else {
            status = "Not loaded yet"
        }
        menu.addItem(infoItem(styled("Ork Quota · \(status)", monoBold, .secondaryLabelColor), actions))
        if let errorText = model.lastError {
            menu.addItem(infoItem(styled("⚠ \(errorText.prefix(120))", mono, .systemRed), actions))
        }
        if loaded && model.accounts.isEmpty && model.lastError == nil {
            menu.addItem(.separator())
            menu.addItem(infoItem(styled("  No accounts found", mono, .secondaryLabelColor), actions))
        }

        for account in model.accounts {
            appendAccountSection(to: menu, account: account, now: model.now, collapsed: collapsed, actions: actions)
        }
        if !model.lanes.isEmpty {
            appendRankingSection(to: menu, lanes: model.lanes, now: model.now, collapsed: collapsed, actions: actions)
        }
        appendFooterItems(to: menu, barStyle: barStyle, hideWhenHerdrActive: hideWhenHerdrActive, actions: actions)
    }

    private func appendAccountSection(to menu: NSMenu, account: AccountView, now: Date, collapsed: Set<String>, actions: MenuActions) {
        menu.addItem(.separator())
        let headingColor = QuotaColors.color(for: account.headlineLevel)
        let heading = NSMutableAttributedString(attributedString: styled(account.label, monoBold, headingColor))
        if let plan = account.plan {
            heading.append(styled("  \(plan)", mono, .secondaryLabelColor))
        }

        var rows: [NSMenuItem] = []
        if let problem = account.problem {
            let hasData = !account.windows.isEmpty || account.credits != nil
            let ageNote = account.ageText.map { ", showing data from \($0) ago" } ?? ", showing previous data"
            let suffix = hasData ? ageNote : ""
            rows.append(infoItem(styled("  ⚠ \(problem.prefix(90))\(suffix)", mono, .systemRed), actions))
        }

        for window in account.windows {
            let isDead = window.exhausted || window.blockedBy != nil
            let line = NSMutableAttributedString(attributedString: styled("  " + pad(window.label, 20)))
            let amountText = isDead ? "   " + QuotaSymbols.skull : String(format: "%3d%%", Int(window.pct.rounded(.down)))
            let barText = progressBar(window.blockedBy == nil ? window.pct : 0) + " " + amountText
            line.append(styled(barText, mono, QuotaColors.color(for: isDead ? .out : window.level)))

            let resetNote: String
            if let blockedBy = window.blockedBy {
                resetNote = "  unusable until the \(blockedBy) limit resets"
            } else if window.awaitingRefresh {
                resetNote = "  rollover due; awaiting refresh"
            } else if let resetsAt = window.resetsAt {
                resetNote = "  resets \(QuotaFormat.clock(resetsAt, now: now)) (\(QuotaFormat.relative(resetsAt, now: now)))"
            } else {
                resetNote = "  not started"
            }
            line.append(styled(resetNote, mono, .secondaryLabelColor))
            rows.append(infoItem(line, actions))
        }

        if let credits = account.credits {
            let resetSuffix = credits.resetsAt.map { " · resets \(QuotaFormat.shortDate($0))" } ?? ""
            let balanceLine = "  " + pad("Credit balance", 20) + credits.coinText + " left" + resetSuffix
            rows.append(infoItem(styled(balanceLine, mono, QuotaColors.color(for: credits.level)), actions))
            if let spent = credits.spentText {
                rows.append(infoItem(styled("  " + pad("Spent", 20) + spent, mono, .secondaryLabelColor), actions))
            }
            for part in credits.parts {
                rows.append(infoItem(styled("  " + part, mono, .secondaryLabelColor), actions))
            }
        }
        if let count = account.bankedResets {
            let bankedLine = "  " + pad("Banked resets", 20) + "\(count) available" + (account.stale ? " (last reported)" : "")
            rows.append(infoItem(styled(bankedLine, mono, .secondaryLabelColor), actions))
        }

        addSection(
            to: menu,
            key: "account:\(account.id)",
            label: heading,
            summary: accountSummary(account, now: now),
            children: rows,
            collapsed: collapsed,
            onToggle: actions.onToggleSection
        )
    }

    private func appendRankingSection(to menu: NSMenu, lanes: [LaneView], now: Date, collapsed: Set<String>, actions: MenuActions) {
        menu.addItem(.separator())
        var rows: [NSMenuItem] = []
        var best = NSMutableAttributedString()
        var rank = 0

        for lane in lanes {
            let isAvailable = lane.status == "available"
            let isUsable = isAvailable || lane.status == "credits"
            let line = NSMutableAttributedString()
            if isUsable {
                rank += 1
                line.append(styled(" \(rank)  "))
            } else {
                line.append(styled(" ✗  ", mono, .systemRed))
            }
            line.append(styled(pad(lane.label, 28), mono, isUsable ? .labelColor : .secondaryLabelColor))
            if isAvailable, let points = lane.surplusPts {
                line.append(styled(String(format: "%+4d pts  ", points), mono, paceStatus(points).color))
            } else {
                line.append(styled(String(repeating: " ", count: 10)))
            }
            let (note, noteColor) = laneNote(lane, now: now)
            line.append(styled(note, mono, noteColor))

            if isUsable, rank == 1 {
                best = NSMutableAttributedString(attributedString: styled("1  " + lane.label, mono, .secondaryLabelColor))
                if isAvailable, let points = lane.surplusPts {
                    best.append(styled(String(format: "  %+d pts", points), mono, .secondaryLabelColor))
                }
            }
            let item = infoItem(line, actions)
            if !lane.advice.isEmpty {
                item.toolTip = lane.advice
            }
            rows.append(item)
        }

        addSection(
            to: menu,
            key: "ranking",
            label: styled("Where to spend next", monoBold, .secondaryLabelColor),
            summary: best,
            children: rows,
            collapsed: collapsed,
            onToggle: actions.onToggleSection
        )
    }

    private func appendFooterItems(to menu: NSMenu, barStyle: BarStyle, hideWhenHerdrActive: Bool, actions: MenuActions) {
        menu.addItem(.separator())
        let styleSubmenu = NSMenu()
        let styleChoices: [(String, BarStyle)] = [("Full Pills", .full), ("Compact Weekly Numbers", .compact), ("Icon Only", .icon)]
        for (title, style) in styleChoices {
            let item = NSMenuItem(title: title, action: actions.selectStyle, keyEquivalent: "")
            item.target = actions.target
            item.representedObject = style.rawValue
            item.state = barStyle == style ? .on : .off
            styleSubmenu.addItem(item)
        }
        let styleRow = NSMenuItem(title: "Menu Bar Style", action: nil, keyEquivalent: "")
        styleRow.submenu = styleSubmenu
        menu.addItem(styleRow)

        let hideItem = NSMenuItem(title: "Hide When Using Herdr", action: actions.toggleHideHerdr, keyEquivalent: "")
        hideItem.target = actions.target
        hideItem.state = hideWhenHerdrActive ? .on : .off
        menu.addItem(hideItem)

        let helpSubmenu = NSMenu(title: "Display Help")
        let helpLines = [
            "Menu bar: 5-hour % · weekly % + time to rollover",
            "🪙 Remaining credits",
            "☠ Used up · ⏳ Spend before rollover",
            "G: Gemini · C: Claude & GPT",
            "Double-click the bar to cycle Full / Compact / Icon",
        ]
        for line in helpLines {
            helpSubmenu.addItem(infoItem(styled(line), actions))
        }
        let helpRow = NSMenuItem(title: "Display Help", action: nil, keyEquivalent: "")
        helpRow.submenu = helpSubmenu
        menu.addItem(helpRow)

        menu.addItem(actionItem("Refresh Now", actions.refreshNow, "r", actions))
        menu.addItem(actionItem("Quit Ork Quota", actions.quit, "q", actions))
    }

    func applySection(_ key: String, collapsed: Set<String>) {
        guard let section = sections[key] else {
            return
        }
        let isCollapsed = collapsed.contains(key)
        for child in section.children {
            child.isHidden = isCollapsed
        }
        section.row.expanded = !isCollapsed
        section.row.label = isCollapsed ? joined(section.label, section.summary) : section.label
        section.item.title = (isCollapsed ? "▸ " : "▾ ") + section.row.label.string
    }

    private func addSection(
        to menu: NSMenu,
        key: String,
        label: NSAttributedString,
        summary: NSAttributedString,
        children: [NSMenuItem],
        collapsed: Set<String>,
        onToggle: @escaping (String) -> Void
    ) {
        let widest = max(DisclosureRow.width(of: label), DisclosureRow.width(of: joined(label, summary)))
        let row = DisclosureRow(label: label, expanded: true, width: widest) { onToggle(key) }
        let item = NSMenuItem(title: label.string, action: nil, keyEquivalent: "")
        item.view = row
        menu.addItem(item)
        children.forEach(menu.addItem)
        sections[key] = Section(row: row, item: item, label: label, summary: summary, children: children)
        applySection(key, collapsed: collapsed)
    }

    private func laneNote(_ lane: LaneView, now: Date) -> (String, NSColor) {
        if lane.awaitingRefresh {
            return ("rollover due", .secondaryLabelColor)
        }
        if lane.status == "error" {
            return ("no data", .systemRed)
        }
        if lane.status == "blocked" {
            let note = lane.blockedUntil.map { "back \(QuotaFormat.clock($0, now: now)) (\(QuotaFormat.relative($0, now: now)))" }
            return (note ?? "exhausted", .secondaryLabelColor)
        }
        let staleSuffix = lane.stale ? " · stale" : ""
        if lane.status == "credits" {
            return ("on credits" + staleSuffix, .secondaryLabelColor)
        }
        if lane.expiring {
            let note = lane.expiresAt.map { "\(QuotaSymbols.expiring) spend in \(QuotaFormat.relative($0, now: now))" + staleSuffix }
            return (note ?? "\(QuotaSymbols.expiring) expiring soon" + staleSuffix, .systemOrange)
        }
        if lane.lowRoom {
            return ("only \(Int(lane.availableNowPct.rounded(.down)))% now · small tasks" + staleSuffix, .systemOrange)
        }
        if let points = lane.surplusPts {
            return (paceStatus(points).text + staleSuffix, .secondaryLabelColor)
        }
        return ("available" + staleSuffix, .secondaryLabelColor)
    }

    private func paceStatus(_ points: Int) -> (text: String, color: NSColor) {
        if points >= 15 {
            return ("spend freely", .systemGreen)
        }
        return points <= -10 ? ("using faster than even pace", .systemOrange) : ("on pace", .secondaryLabelColor)
    }

    private func joined(_ first: NSAttributedString, _ second: NSAttributedString) -> NSAttributedString {
        let combined = NSMutableAttributedString(attributedString: first)
        if second.length > 0 {
            combined.append(styled("   "))
            combined.append(second)
        }
        return combined
    }

    private func styled(_ text: String, _ font: NSFont? = nil, _ color: NSColor = .labelColor) -> NSAttributedString {
        NSAttributedString(string: text, attributes: [.font: font ?? mono, .foregroundColor: color])
    }

    private func pad(_ text: String, _ targetWidth: Int) -> String {
        text.count >= targetWidth ? text : text + String(repeating: " ", count: targetWidth - text.count)
    }

    private func progressBar(_ pct: Double, width: Int = 12) -> String {
        let filled = max(0, min(width, Int((pct / 100.0 * Double(width)).rounded())))
        return String(repeating: "█", count: filled) + String(repeating: "░", count: width - filled)
    }

    private func infoItem(_ title: NSAttributedString, _ actions: MenuActions) -> NSMenuItem {
        let item = NSMenuItem(title: title.string, action: actions.noop, keyEquivalent: "")
        item.attributedTitle = title
        item.target = actions.target
        return item
    }

    private func actionItem(_ title: String, _ action: Selector, _ keyEquivalent: String, _ actions: MenuActions) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: keyEquivalent)
        item.target = actions.target
        return item
    }
}
