import AppKit

// Draws the menu bar title image (Full Pills, Compact Weekly Numbers, Icon Only) and headless PNGs.

enum QuotaColors {
    static func color(for level: QuotaLevel) -> NSColor {
        switch level {
        case .ok: return .systemGreen
        case .mid: return .systemOrange
        case .low, .out, .error: return .systemRed
        case .awaiting: return .secondaryLabelColor
        }
    }
    static func labelTint(_ alpha: CGFloat) -> NSColor {
        NSColor(name: nil) { ($0.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? NSColor.white : NSColor.black).withAlphaComponent(alpha) }
    }
    static func levelText(_ tint: NSColor) -> NSColor {
        NSColor(name: nil) {
            $0.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? tint : (tint.usingColorSpace(.deviceRGB)?.blended(withFraction: 0.4, of: .black) ?? tint)
        }
    }
}

enum TitleRenderer {
    private static let labelFont = NSFont.systemFont(ofSize: 10.5, weight: .medium)
    private static let tagFont = NSFont.systemFont(ofSize: 8, weight: .bold)
    private static let numberFont = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .semibold)
    private static let timeFont = NSFont.monospacedDigitSystemFont(ofSize: 8.5, weight: .semibold)
    private static let skullFont = NSFont.systemFont(ofSize: 13, weight: .regular)
    private static let markFont = NSFont.systemFont(ofSize: 8.5, weight: .regular)
    private static let failedMark = "\u{26A0}\u{FE0E}"

    private struct Run { let text: String; let font: NSFont; let color: NSColor; let gap: CGFloat; var raise: CGFloat = 0 }
    private static func width(_ s: String, _ f: NSFont) -> CGFloat { ceil(NSAttributedString(string: s, attributes: [.font: f]).size().width) }
    private static func tint(_ lv: QuotaLevel) -> NSColor { QuotaColors.levelText(QuotaColors.color(for: lv)) }

    private static func runs(for pill: ProviderPillView, now: Date) -> [Run] {
        let muted = QuotaColors.labelTint(0.75)
        var out = [Run(text: pill.label, font: labelFont, color: .labelColor, gap: 0)]
        for (i, pool) in pill.pools.enumerated() {
            if i > 0 { out.append(Run(text: "\u{2502}", font: labelFont, color: QuotaColors.labelTint(0.35), gap: 3)) }
            if let tag = pool.tag { out.append(Run(text: tag, font: tagFont, color: muted, gap: i > 0 ? 3 : 4, raise: -2)) }
            let lead: CGFloat = pool.tag == nil ? 4 : 1
            if let cr = pool.credits {
                out.append(Run(text: cr.coinText, font: numberFont, color: tint(cr.level), gap: lead))
                let back = QuotaFormat.timeLeft(pool.weekly?.resetsAt, now: now)
                if !back.isEmpty { out.append(Run(text: back, font: timeFont, color: muted, gap: 2, raise: -1.5)) }
                continue
            }
            if let wk = pool.weekly, wk.exhausted {
                out.append(Run(text: QuotaSymbols.skull, font: skullFont, color: tint(.out), gap: lead))
                let back = QuotaFormat.timeLeft(wk.resetsAt, now: now)
                if !back.isEmpty { out.append(Run(text: back, font: timeFont, color: muted, gap: 1, raise: -1.5)) }
                continue
            }
            if let s = pool.short {
                out.append(Run(text: s.exhausted ? QuotaSymbols.skull : "\(Int(s.pct.rounded(.down)))", font: s.exhausted ? skullFont : numberFont, color: tint(s.level), gap: lead))
            }
            if let wk = pool.weekly {
                if pool.short != nil { out.append(Run(text: "\u{00B7}", font: numberFont, color: muted, gap: 1)) }
                out.append(Run(text: "\(Int(wk.pct.rounded(.down)))", font: numberFont, color: tint(wk.level), gap: pool.short == nil ? lead : 1))
                let left = wk.awaitingRefresh ? "now" : QuotaFormat.timeLeft(wk.resetsAt, now: now)
                if !left.isEmpty { out.append(Run(text: left, font: timeFont, color: wk.expiring ? QuotaColors.levelText(.systemOrange) : muted, gap: 2, raise: -1.5)) }
                if wk.expiring { out.append(Run(text: QuotaSymbols.expiring, font: markFont, color: .labelColor, gap: 1)) }
            }
        }
        if pill.stale { out.append(Run(text: "!", font: numberFont, color: .systemRed, gap: 1)) }
        return out
    }

    private static func compactRuns(_ pills: [ProviderPillView]) -> [Run] {
        let muted = QuotaColors.labelTint(0.75)
        var out: [Run] = []
        for (i, pill) in pills.enumerated() {
            out.append(Run(text: pill.label, font: tagFont, color: muted, gap: i > 0 ? 5 : 0, raise: -2))
            for (j, pool) in pill.pools.enumerated() {
                if j > 0 { out.append(Run(text: "\u{00B7}", font: numberFont, color: muted, gap: 1)) }
                let lead: CGFloat = j > 0 ? 1 : 2
                if let cr = pool.credits { out.append(Run(text: cr.coinText, font: numberFont, color: tint(cr.level), gap: lead)); continue }
                guard let g = pool.weekly ?? pool.short else { continue }
                if g.exhausted { out.append(Run(text: QuotaSymbols.skull, font: skullFont, color: tint(.out), gap: lead)) }
                else {
                    out.append(Run(text: "\(Int(g.pct.rounded(.down)))", font: numberFont, color: tint(g.level), gap: lead))
                    if g.expiring { out.append(Run(text: QuotaSymbols.expiring, font: markFont, color: .labelColor, gap: 1)) }
                }
            }
            if pill.stale { out.append(Run(text: "!", font: numberFont, color: .systemRed, gap: 1)) }
        }
        return out
    }

    private static func iconImage(_ model: QuotaModel) -> NSImage {
        let bars: [(pct: CGFloat, level: QuotaLevel)] = model.pills.isEmpty ? [(0.6, .ok), (0.85, .ok), (0.4, .mid)] : model.pills.map { pill in
            var worst = 100.0, lv: QuotaLevel = .ok
            for pool in pill.pools {
                if let cr = pool.credits { worst = min(worst, cr.level == .out ? 8 : 75); if cr.level == .out { lv = .out }; continue }
                for g in [pool.short, pool.weekly].compactMap({ $0 }) {
                    if g.exhausted { worst = 8; lv = .out } else if g.pct < worst { worst = g.pct; lv = g.level }
                }
            }
            return (CGFloat(max(12, min(100, worst))) / 100.0, pill.stale ? .error : lv)
        }
        let h: CGFloat = 22, boxH: CGFloat = 18, barW: CGFloat = 3, gap: CGFloat = 2
        let innerW = CGFloat(bars.count) * barW + CGFloat(max(0, bars.count - 1)) * gap, boxW = max(18, 10 + innerW)
        let total = boxW + (model.refreshFailed ? 3 + width(failedMark, labelFont) : 0)
        let img = NSImage(size: NSSize(width: total, height: h), flipped: false) { _ in
            NSColor.labelColor.withAlphaComponent(0.13).setFill()
            NSBezierPath(roundedRect: NSRect(x: 0, y: (h - boxH) / 2, width: boxW, height: boxH), xRadius: 5, yRadius: 5).fill()
            let maxH: CGFloat = 11, baseY = (h - maxH) / 2
            var bx = (boxW - innerW) / 2
            for b in bars {
                QuotaColors.labelTint(0.18).setFill()
                NSBezierPath(roundedRect: NSRect(x: bx, y: baseY, width: barW, height: maxH), xRadius: 1.2, yRadius: 1.2).fill()
                tint(b.level).setFill()
                NSBezierPath(roundedRect: NSRect(x: bx, y: baseY, width: barW, height: max(2.5, round(maxH * b.pct))), xRadius: 1.2, yRadius: 1.2).fill()
                bx += barW + gap
            }
            if model.refreshFailed {
                let t = NSAttributedString(string: failedMark, attributes: [.font: labelFont, .foregroundColor: NSColor.systemRed])
                t.draw(at: NSPoint(x: boxW + 3, y: (h - t.size().height) / 2))
            }
            return true
        }
        img.isTemplate = false; return img
    }

    static func barImage(_ model: QuotaModel, style: BarStyle) -> NSImage {
        if style == .icon { return iconImage(model) }
        let compact = style == .compact, h: CGFloat = 22, boxH: CGFloat = 18, inset: CGFloat = compact ? 5 : 6, gap: CGFloat = 4
        let pillRuns = compact ? (model.pills.isEmpty ? [] : [compactRuns(model.pills)]) : model.pills.map { runs(for: $0, now: model.now) }
        let widths = pillRuns.map { 2 * inset + $0.reduce(0) { $0 + $1.gap + width($1.text, $1.font) } }
        let unavail = model.unavailable.map { "\($0) ?" }.joined(separator: "  ")
        var total = widths.reduce(0, +) + CGFloat(max(0, widths.count - 1)) * gap
        if !unavail.isEmpty { total += (total > 0 ? gap : 0) + width(unavail, labelFont) }
        if model.refreshFailed { total += (total > 0 ? gap : 0) + width(failedMark, labelFont) }
        let img = NSImage(size: NSSize(width: max(total, 1), height: h), flipped: false) { _ in
            func draw(_ s: String, _ f: NSFont, _ c: NSColor, at x: CGFloat, raise: CGFloat = 0) -> CGFloat {
                let t = NSAttributedString(string: s, attributes: [.font: f, .foregroundColor: c])
                t.draw(at: NSPoint(x: x, y: (h - t.size().height) / 2 + raise)); return ceil(t.size().width)
            }
            var x: CGFloat = 0
            for (i, list) in pillRuns.enumerated() {
                if i > 0 { x += gap }
                NSColor.labelColor.withAlphaComponent(0.13).setFill()
                NSBezierPath(roundedRect: NSRect(x: x, y: (h - boxH) / 2, width: widths[i], height: boxH), xRadius: 5, yRadius: 5).fill()
                var cx = x + inset
                for r in list { cx += r.gap; cx += draw(r.text, r.font, r.color, at: cx, raise: r.raise) }
                x += widths[i]
            }
            if !unavail.isEmpty { if x > 0 { x += gap }; x += draw(unavail, labelFont, .systemRed, at: x) }
            if model.refreshFailed { if x > 0 { x += gap }; _ = draw(failedMark, labelFont, .systemRed, at: x) }
            return true
        }
        img.isTemplate = false; return img
    }

    static func fallbackTitle(_ model: QuotaModel, loaded: Bool) -> String? {
        if !loaded && model.accounts.isEmpty { return model.refreshFailed ? "AI ⚠" : "AI …" }
        return (model.pills.isEmpty && model.unavailable.isEmpty) ? (model.refreshFailed ? "AI ⚠" : "AI –") : nil
    }

    static func summary(_ model: QuotaModel, style: BarStyle = .full, loaded: Bool = true) -> String {
        if let fb = fallbackTitle(model, loaded: loaded) { return fb }
        var tail: [String] = []
        if !model.unavailable.isEmpty { tail.append(model.unavailable.map { "\($0) ?" }.joined(separator: " · ")) }
        if model.refreshFailed { tail.append("refresh failed") }
        if style == .icon {
            let names = model.pills.map { "\($0.label)\($0.stale ? "!" : "")" }
            return (["icon(" + (names.isEmpty ? "empty" : names.joined(separator: ",")) + ")"] + tail).joined(separator: " · ")
        }
        let body = model.pills.map { pill -> String in
            let ps = pill.pools.compactMap { p -> String? in
                let tag = style == .compact ? "" : (p.tag ?? "")
                if let cr = p.credits {
                    let b = style == .compact ? "" : QuotaFormat.timeLeft(p.weekly?.resetsAt, now: model.now)
                    return b.isEmpty ? "\(tag)\(cr.spokenText)" : "\(tag)\(cr.spokenText) \(b)"
                }
                if style == .compact {
                    guard let g = p.weekly ?? p.short else { return nil }
                    return g.exhausted ? QuotaSymbols.skull : "\(Int(g.pct.rounded(.down)))" + (g.expiring ? QuotaSymbols.expiring : "")
                }
                if let wk = p.weekly, wk.exhausted { return "\(tag)\(QuotaSymbols.skull)\(QuotaFormat.timeLeft(wk.resetsAt, now: model.now))" }
                var vals: [String] = []
                if let s = p.short { vals.append(s.exhausted ? QuotaSymbols.skull : "\(Int(s.pct.rounded(.down)))") }
                if let wk = p.weekly {
                    let left = wk.awaitingRefresh ? "now" : QuotaFormat.timeLeft(wk.resetsAt, now: model.now)
                    vals.append("\(Int(wk.pct.rounded(.down)))\(left.isEmpty ? "" : " \(left)")" + (wk.expiring ? QuotaSymbols.expiring : ""))
                }
                return tag + vals.joined(separator: "\u{00B7}")
            }
            return "\(pill.label) \(ps.joined(separator: style == .compact ? "\u{00B7}" : " "))\(pill.stale ? "!" : "")"
        }
        return (body + tail).joined(separator: style == .compact ? " " : " · ")
    }

    static func hoverTooltip(_ model: QuotaModel, accountSummary: (AccountView) -> String) -> String {
        var lines = [summary(model, style: .full)]
        for acc in model.accounts { let s = accountSummary(acc); if !s.isEmpty { lines.append("\(acc.label): \(s)") } }
        if let top = model.lanes.first(where: { $0.status == "available" || $0.status == "credits" }) {
            lines.append("Spend next: \(top.label)" + (top.surplusPts.map { String(format: " (%+d pts)", $0) } ?? ""))
        }
        return lines.joined(separator: "\n")
    }

    static func renderPNG(_ model: QuotaModel, style: BarStyle, light: Bool, to path: String) -> Bool {
        let image: NSImage = fallbackTitle(model, loaded: true).map { fb in
            let f = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
            let w = max(24, ceil(NSAttributedString(string: fb, attributes: [.font: f]).size().width) + 8)
            return NSImage(size: NSSize(width: w, height: 22), flipped: false) { _ in
                let a = NSAttributedString(string: fb, attributes: [.font: f, .foregroundColor: NSColor.labelColor])
                a.draw(at: NSPoint(x: 4, y: (22 - a.size().height) / 2)); return true
            }
        } ?? barImage(model, style: style)
        guard let app = NSAppearance(named: light ? .aqua : .darkAqua),
              let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: max(1, Int(image.size.width * 2)), pixelsHigh: max(1, Int(image.size.height * 2)), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
        else { return false }
        rep.size = image.size
        app.performAsCurrentDrawingAppearance {
            NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
            (light ? NSColor(white: 0.93, alpha: 1) : NSColor(white: 0.16, alpha: 1)).setFill()
            NSRect(origin: .zero, size: image.size).fill(); image.draw(in: NSRect(origin: .zero, size: image.size))
            NSGraphicsContext.restoreGraphicsState()
        }
        return rep.representation(using: .png, properties: [:]).flatMap { try? $0.write(to: URL(fileURLWithPath: path)) } != nil
    }
}
