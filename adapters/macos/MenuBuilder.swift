import AppKit

// Expandable menu rows and dropdown menu construction for `ork quota --json`.

final class DisclosureRow: NSView {
    static let height: CGFloat = 22
    private static let arrowX: CGFloat = 9, textX: CGFloat = 22
    var expanded: Bool { didSet { needsDisplay = true } }
    var label: NSAttributedString { didSet { needsDisplay = true } }
    private let onToggle: () -> Void

    init(label: NSAttributedString, expanded: Bool, width: CGFloat, onToggle: @escaping () -> Void) {
        self.label = label; self.expanded = expanded; self.onToggle = onToggle
        super.init(frame: NSRect(x: 0, y: 0, width: DisclosureRow.textX + width + 16, height: DisclosureRow.height))
        autoresizingMask = [.width]
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }
    static func width(of text: NSAttributedString) -> CGFloat { ceil(text.size().width) }
    override func mouseUp(with event: NSEvent) { onToggle() }

    override func draw(_ dirtyRect: NSRect) {
        let hi = enclosingMenuItem?.isHighlighted == true
        if hi {
            NSColor.selectedContentBackgroundColor.setFill()
            NSBezierPath(roundedRect: bounds.insetBy(dx: 5, dy: 0), xRadius: 4, yRadius: 4).fill()
        }
        let text = NSMutableAttributedString(attributedString: label)
        let font = text.length > 0 ? text.attribute(.font, at: 0, effectiveRange: nil) as? NSFont : nil
        let arrow = NSMutableAttributedString(string: expanded ? "▾" : "▸", attributes: [.font: font ?? NSFont.menuFont(ofSize: 12), .foregroundColor: NSColor.secondaryLabelColor])
        if hi { for s in [text, arrow] { s.addAttribute(.foregroundColor, value: NSColor.selectedMenuItemTextColor, range: NSRange(location: 0, length: s.length)) } }
        let y = (bounds.height - text.size().height) / 2
        arrow.draw(at: NSPoint(x: DisclosureRow.arrowX, y: y)); text.draw(at: NSPoint(x: DisclosureRow.textX, y: y))
    }

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .disclosureTriangle }
    override func accessibilityLabel() -> String? { label.string }
    override func accessibilityValue() -> Any? { expanded ? 1 : 0 }
    override func accessibilityPerformPress() -> Bool { onToggle(); return true }
}

struct MenuActions {
    weak var target: AnyObject?
    let noop: Selector, selectStyle: Selector, toggleHideHerdr: Selector, refreshNow: Selector, quit: Selector
    let onToggleSection: (String) -> Void
}

final class MenuController {
    private struct Section { let row: DisclosureRow; let item: NSMenuItem; let label: NSAttributedString; let summary: NSAttributedString; let children: [NSMenuItem] }
    private let mono = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
    private let monoBold = NSFont.monospacedSystemFont(ofSize: 12, weight: .semibold)
    private var sections: [String: Section] = [:]

    func accountSummary(_ account: AccountView, now: Date) -> NSAttributedString {
        let s = NSMutableAttributedString()
        if account.problem != nil { s.append(styled("⚠ ", mono, .systemRed)) }
        if let cr = account.pillCredits {
            s.append(styled(cr.coinText + " left", mono, QuotaColors.color(for: cr.level)))
            if let r = account.pillWeeklyReset {
                let left = QuotaFormat.timeLeft(r, now: now)
                if !left.isEmpty { s.append(styled(" · wk back in \(left)", mono, .secondaryLabelColor)) }
            }
            return s
        }
        for (i, w) in account.windows.enumerated() {
            if i > 0 { s.append(styled(" · ", mono, .tertiaryLabelColor)) }
            let dead = w.exhausted || w.blockedBy != nil
            s.append(styled(w.shortLabel + " ", mono, .secondaryLabelColor))
            s.append(styled(dead ? QuotaSymbols.skull : "\(Int(w.pct.rounded(.down)))%", mono, QuotaColors.color(for: dead ? .out : w.level)))
        }
        if account.windows.isEmpty, let problem = account.problem { s.append(styled(String(problem.prefix(60)), mono, .systemRed)) }
        return s
    }

    func rebuild(menu: NSMenu, model: QuotaModel, loaded: Bool, refreshing: Bool, barStyle: BarStyle, hideWhenHerdrActive: Bool, collapsed: Set<String>, actions: MenuActions) {
        menu.removeAllItems(); sections = [:]
        let status = refreshing ? "Refreshing…" : (loaded && model.updatedAt != nil ? "Updated \(QuotaFormat.clock(model.updatedAt!, now: model.now))" : "Not loaded yet")
        menu.addItem(infoItem(styled("Ork Quota · \(status)", monoBold, .secondaryLabelColor), actions))
        if let err = model.lastError { menu.addItem(infoItem(styled("⚠ \(err.prefix(120))", mono, .systemRed), actions)) }
        if loaded && model.accounts.isEmpty && model.lastError == nil {
            menu.addItem(.separator()); menu.addItem(infoItem(styled("  No accounts found", mono, .secondaryLabelColor), actions))
        }

        for acc in model.accounts {
            menu.addItem(.separator())
            let heading = NSMutableAttributedString(attributedString: styled(acc.label, monoBold, QuotaColors.color(for: acc.headlineLevel)))
            if let plan = acc.plan { heading.append(styled("  \(plan)", mono, .secondaryLabelColor)) }
            var rows: [NSMenuItem] = []
            if let problem = acc.problem {
                let hasData = !acc.windows.isEmpty || acc.credits != nil
                let suffix = (hasData && acc.ageText != nil) ? ", showing data from \(acc.ageText!) ago" : (hasData ? ", showing previous data" : "")
                rows.append(infoItem(styled("  ⚠ \(problem.prefix(90))\(suffix)", mono, .systemRed), actions))
            }
            for w in acc.windows {
                let dead = w.exhausted || w.blockedBy != nil
                let line = NSMutableAttributedString(attributedString: styled("  " + pad(w.label, 20)))
                let amt = dead ? "   " + QuotaSymbols.skull : String(format: "%3d%%", Int(w.pct.rounded(.down)))
                line.append(styled(progressBar(w.blockedBy == nil ? w.pct : 0) + " " + amt, mono, QuotaColors.color(for: dead ? .out : w.level)))
                let reset = w.blockedBy.map { "  unusable until the \($0) limit resets" }
                    ?? (w.awaitingRefresh ? "  rollover due; awaiting refresh"
                    : (w.resetsAt.map { "  resets \(QuotaFormat.clock($0, now: model.now)) (\(QuotaFormat.relative($0, now: model.now)))" } ?? "  not started"))
                line.append(styled(reset, mono, .secondaryLabelColor))
                rows.append(infoItem(line, actions))
            }
            if let cr = acc.credits {
                let reset = cr.resetsAt.map { " · resets \(QuotaFormat.shortDate($0))" } ?? ""
                rows.append(infoItem(styled("  " + pad("Credit balance", 20) + cr.coinText + " left" + reset, mono, QuotaColors.color(for: cr.level)), actions))
                if let spent = cr.spentText { rows.append(infoItem(styled("  " + pad("Spent", 20) + spent, mono, .secondaryLabelColor), actions)) }
                for part in cr.parts { rows.append(infoItem(styled("  " + part, mono, .secondaryLabelColor), actions)) }
            }
            if let count = acc.bankedResets {
                rows.append(infoItem(styled("  " + pad("Banked resets", 20) + "\(count) available" + (acc.stale ? " (last reported)" : ""), mono, .secondaryLabelColor), actions))
            }
            addSection(to: menu, key: "account:\(acc.id)", label: heading, summary: accountSummary(acc, now: model.now), children: rows, collapsed: collapsed, onToggle: actions.onToggleSection)
        }

        if !model.lanes.isEmpty {
            menu.addItem(.separator())
            var rows: [NSMenuItem] = [], best = NSMutableAttributedString(), rank = 0
            for lane in model.lanes {
                let avail = lane.status == "available", usable = avail || lane.status == "credits"
                let line = NSMutableAttributedString()
                if usable { rank += 1; line.append(styled(" \(rank)  ")) } else { line.append(styled(" ✗  ", mono, .systemRed)) }
                line.append(styled(pad(lane.label, 28), mono, usable ? .labelColor : .secondaryLabelColor))
                if avail, let pts = lane.surplusPts {
                    line.append(styled(String(format: "%+4d pts  ", pts), mono, pts >= 15 ? .systemGreen : (pts <= -10 ? .systemOrange : .secondaryLabelColor)))
                } else { line.append(styled(String(repeating: " ", count: 10))) }
                let (note, nc) = laneNote(lane, now: model.now)
                line.append(styled(note, mono, nc))
                if usable, rank == 1 {
                    best = NSMutableAttributedString(attributedString: styled("1  " + lane.label, mono, .secondaryLabelColor))
                    if avail, let pts = lane.surplusPts { best.append(styled(String(format: "  %+d pts", pts), mono, .secondaryLabelColor)) }
                }
                let item = infoItem(line, actions)
                if !lane.advice.isEmpty { item.toolTip = lane.advice }
                rows.append(item)
            }
            addSection(to: menu, key: "ranking", label: styled("Where to spend next", monoBold, .secondaryLabelColor), summary: best, children: rows, collapsed: collapsed, onToggle: actions.onToggleSection)
        }

        menu.addItem(.separator())
        let styleSub = NSMenu()
        for (t, s) in [("Full Pills", BarStyle.full), ("Compact Weekly Numbers", .compact), ("Icon Only", .icon)] {
            let it = NSMenuItem(title: t, action: actions.selectStyle, keyEquivalent: "")
            it.target = actions.target; it.representedObject = s.rawValue; it.state = barStyle == s ? .on : .off; styleSub.addItem(it)
        }
        let styleRow = NSMenuItem(title: "Menu Bar Style", action: nil, keyEquivalent: ""); styleRow.submenu = styleSub; menu.addItem(styleRow)
        let hideItem = NSMenuItem(title: "Hide When Using Herdr", action: actions.toggleHideHerdr, keyEquivalent: "")
        hideItem.target = actions.target; hideItem.state = hideWhenHerdrActive ? .on : .off; menu.addItem(hideItem)
        let helpSub = NSMenu(title: "Display Help")
        for line in ["Menu bar: 5-hour % · weekly % + time to rollover", "🪙 Remaining credits", "☠ Used up · ⏳ Spend before rollover", "G: Gemini · C: Claude & GPT", "Double-click the bar to cycle Full / Compact / Icon"] {
            helpSub.addItem(infoItem(styled(line), actions))
        }
        let helpRow = NSMenuItem(title: "Display Help", action: nil, keyEquivalent: ""); helpRow.submenu = helpSub; menu.addItem(helpRow)
        menu.addItem(actionItem("Refresh Now", actions.refreshNow, "r", actions))
        menu.addItem(actionItem("Quit Ork Quota", actions.quit, "q", actions))
    }

    func applySection(_ key: String, collapsed: Set<String>) {
        guard let sec = sections[key] else { return }
        let isCol = collapsed.contains(key)
        sec.children.forEach { $0.isHidden = isCol }; sec.row.expanded = !isCol
        sec.row.label = isCol ? joined(sec.label, sec.summary) : sec.label
        sec.item.title = (isCol ? "▸ " : "▾ ") + sec.row.label.string
    }

    private func addSection(to menu: NSMenu, key: String, label: NSAttributedString, summary: NSAttributedString, children: [NSMenuItem], collapsed: Set<String>, onToggle: @escaping (String) -> Void) {
        let widest = max(DisclosureRow.width(of: label), DisclosureRow.width(of: joined(label, summary)))
        let row = DisclosureRow(label: label, expanded: true, width: widest) { onToggle(key) }
        let item = NSMenuItem(title: label.string, action: nil, keyEquivalent: ""); item.view = row
        menu.addItem(item); children.forEach(menu.addItem)
        sections[key] = Section(row: row, item: item, label: label, summary: summary, children: children)
        applySection(key, collapsed: collapsed)
    }

    private func laneNote(_ lane: LaneView, now: Date) -> (String, NSColor) {
        if lane.awaitingRefresh { return ("rollover due", .secondaryLabelColor) }
        if lane.status == "error" { return ("no data", .systemRed) }
        if lane.status == "blocked" { return (lane.blockedUntil.map { "back \(QuotaFormat.clock($0, now: now)) (\(QuotaFormat.relative($0, now: now)))" } ?? "exhausted", .secondaryLabelColor) }
        let sfx = lane.stale ? " · stale" : ""
        if lane.status == "credits" { return ("on credits" + sfx, .secondaryLabelColor) }
        if lane.expiring { return (lane.expiresAt.map { "\(QuotaSymbols.expiring) spend in \(QuotaFormat.relative($0, now: now))" + sfx } ?? "\(QuotaSymbols.expiring) expiring soon" + sfx, .systemOrange) }
        if lane.lowRoom { return ("only \(Int(lane.availableNowPct.rounded(.down)))% now · small tasks" + sfx, .systemOrange) }
        if let pts = lane.surplusPts { return ((pts >= 15 ? "spend freely" : (pts <= -10 ? "using faster than even pace" : "on pace")) + sfx, .secondaryLabelColor) }
        return ("available" + sfx, .secondaryLabelColor)
    }

    private func joined(_ a: NSAttributedString, _ b: NSAttributedString) -> NSAttributedString {
        let s = NSMutableAttributedString(attributedString: a); if b.length > 0 { s.append(styled("   ")); s.append(b) }; return s
    }
    private func styled(_ s: String, _ font: NSFont? = nil, _ color: NSColor = .labelColor) -> NSAttributedString {
        NSAttributedString(string: s, attributes: [.font: font ?? mono, .foregroundColor: color])
    }
    private func pad(_ s: String, _ w: Int) -> String { s.count >= w ? s : s + String(repeating: " ", count: w - s.count) }
    private func progressBar(_ pct: Double, width: Int = 12) -> String {
        let f = max(0, min(width, Int((pct / 100.0 * Double(width)).rounded())))
        return String(repeating: "█", count: f) + String(repeating: "░", count: width - f)
    }
    private func infoItem(_ t: NSAttributedString, _ a: MenuActions) -> NSMenuItem {
        let it = NSMenuItem(title: t.string, action: a.noop, keyEquivalent: ""); it.attributedTitle = t; it.target = a.target; return it
    }
    private func actionItem(_ t: String, _ act: Selector, _ k: String, _ a: MenuActions) -> NSMenuItem {
        let it = NSMenuItem(title: t, action: act, keyEquivalent: k); it.target = a.target; return it
    }
}
