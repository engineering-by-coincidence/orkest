import AppKit

// Draws the menu bar title image (Full Pills, Compact Weekly Numbers, Icon Only) and headless PNGs.

enum QuotaColors {
    static func color(for level: QuotaLevel) -> NSColor {
        switch level {
        case .ok:
            return .systemGreen
        case .mid:
            return .systemOrange
        case .low, .out, .error:
            return .systemRed
        case .awaiting:
            return .secondaryLabelColor
        }
    }

    static func labelTint(_ alpha: CGFloat) -> NSColor {
        NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            return (isDark ? NSColor.white : NSColor.black).withAlphaComponent(alpha)
        }
    }

    static func levelText(_ tint: NSColor) -> NSColor {
        NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            if isDark {
                return tint
            }
            return tint.usingColorSpace(.deviceRGB)?.blended(withFraction: 0.4, of: .black) ?? tint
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

    private struct Run {
        let text: String
        let font: NSFont
        let color: NSColor
        let gap: CGFloat
        var raise: CGFloat = 0
    }

    private static func width(_ string: String, _ font: NSFont) -> CGFloat {
        ceil(NSAttributedString(string: string, attributes: [.font: font]).size().width)
    }

    private static func tint(_ level: QuotaLevel) -> NSColor {
        QuotaColors.levelText(QuotaColors.color(for: level))
    }

    private static func runs(for pill: ProviderPillView, now: Date) -> [Run] {
        let muted = QuotaColors.labelTint(0.75)
        var output = [Run(text: pill.label, font: labelFont, color: .labelColor, gap: 0)]

        for (index, pool) in pill.pools.enumerated() {
            if index > 0 {
                output.append(Run(text: "\u{2502}", font: labelFont, color: QuotaColors.labelTint(0.35), gap: 3))
            }
            if let tag = pool.tag {
                let tagGap: CGFloat = index > 0 ? 3 : 4
                output.append(Run(text: tag, font: tagFont, color: muted, gap: tagGap, raise: -2))
            }
            let lead: CGFloat = pool.tag == nil ? 4 : 1

            if let credits = pool.credits {
                output.append(Run(text: credits.coinText, font: numberFont, color: tint(credits.level), gap: lead))
                let back = QuotaFormat.timeLeft(pool.weekly?.resetsAt, now: now)
                if !back.isEmpty {
                    output.append(Run(text: back, font: timeFont, color: muted, gap: 2, raise: -1.5))
                }
                continue
            }

            if let weekly = pool.weekly, weekly.exhausted {
                output.append(Run(text: QuotaSymbols.skull, font: skullFont, color: tint(.out), gap: lead))
                let back = QuotaFormat.timeLeft(weekly.resetsAt, now: now)
                if !back.isEmpty {
                    output.append(Run(text: back, font: timeFont, color: muted, gap: 1, raise: -1.5))
                }
                continue
            }

            if let shortGauge = pool.short {
                let shortText = shortGauge.exhausted ? QuotaSymbols.skull : "\(Int(shortGauge.pct.rounded(.down)))"
                let shortFont = shortGauge.exhausted ? skullFont : numberFont
                output.append(Run(text: shortText, font: shortFont, color: tint(shortGauge.level), gap: lead))
            }

            if let weekly = pool.weekly {
                if pool.short != nil {
                    output.append(Run(text: "\u{00B7}", font: numberFont, color: muted, gap: 1))
                }
                let weeklyGap: CGFloat = pool.short == nil ? lead : 1
                let weeklyText = "\(Int(weekly.pct.rounded(.down)))"
                output.append(Run(text: weeklyText, font: numberFont, color: tint(weekly.level), gap: weeklyGap))
                let left = weekly.awaitingRefresh ? "now" : QuotaFormat.timeLeft(weekly.resetsAt, now: now)
                if !left.isEmpty {
                    let timeColor = weekly.expiring ? QuotaColors.levelText(.systemOrange) : muted
                    output.append(Run(text: left, font: timeFont, color: timeColor, gap: 2, raise: -1.5))
                }
                if weekly.expiring {
                    output.append(Run(text: QuotaSymbols.expiring, font: markFont, color: .labelColor, gap: 1))
                }
            }
        }

        if pill.stale {
            output.append(Run(text: "!", font: numberFont, color: .systemRed, gap: 1))
        }
        return output
    }

    private static func compactRuns(_ pills: [ProviderPillView]) -> [Run] {
        let muted = QuotaColors.labelTint(0.75)
        var output: [Run] = []

        for (pillIndex, pill) in pills.enumerated() {
            let pillGap: CGFloat = pillIndex > 0 ? 5 : 0
            output.append(Run(text: pill.label, font: tagFont, color: muted, gap: pillGap, raise: -2))
            for (poolIndex, pool) in pill.pools.enumerated() {
                if poolIndex > 0 {
                    output.append(Run(text: "\u{00B7}", font: numberFont, color: muted, gap: 1))
                }
                let lead: CGFloat = poolIndex > 0 ? 1 : 2
                if let credits = pool.credits {
                    output.append(Run(text: credits.coinText, font: numberFont, color: tint(credits.level), gap: lead))
                    continue
                }
                guard let gauge = pool.weekly ?? pool.short else {
                    continue
                }
                if gauge.exhausted {
                    output.append(Run(text: QuotaSymbols.skull, font: skullFont, color: tint(.out), gap: lead))
                } else {
                    let valueText = "\(Int(gauge.pct.rounded(.down)))"
                    output.append(Run(text: valueText, font: numberFont, color: tint(gauge.level), gap: lead))
                    if gauge.expiring {
                        output.append(Run(text: QuotaSymbols.expiring, font: markFont, color: .labelColor, gap: 1))
                    }
                }
            }
            if pill.stale {
                output.append(Run(text: "!", font: numberFont, color: .systemRed, gap: 1))
            }
        }
        return output
    }

    private static func iconImage(_ model: QuotaModel) -> NSImage {
        let bars: [(pct: CGFloat, level: QuotaLevel)]
        if model.pills.isEmpty {
            bars = [(0.6, .ok), (0.85, .ok), (0.4, .mid)]
        } else {
            bars = model.pills.map { pill in
                var worst = 100.0
                var worstLevel: QuotaLevel = .ok
                for pool in pill.pools {
                    if let credits = pool.credits {
                        worst = min(worst, credits.level == .out ? 8 : 75)
                        if credits.level == .out {
                            worstLevel = .out
                        }
                        continue
                    }
                    for gauge in [pool.short, pool.weekly].compactMap({ $0 }) {
                        if gauge.exhausted {
                            worst = 8
                            worstLevel = .out
                        } else if gauge.pct < worst {
                            worst = gauge.pct
                            worstLevel = gauge.level
                        }
                    }
                }
                let fillFraction = CGFloat(max(12, min(100, worst))) / 100.0
                return (fillFraction, pill.stale ? .error : worstLevel)
            }
        }

        let height: CGFloat = 22
        let boxHeight: CGFloat = 18
        let barWidth: CGFloat = 3
        let gap: CGFloat = 2
        let innerWidth = CGFloat(bars.count) * barWidth + CGFloat(max(0, bars.count - 1)) * gap
        let boxWidth = max(18, 10 + innerWidth)
        let totalWidth = boxWidth + (model.refreshFailed ? 3 + width(failedMark, labelFont) : 0)

        let image = NSImage(size: NSSize(width: totalWidth, height: height), flipped: false) { _ in
            NSColor.labelColor.withAlphaComponent(0.13).setFill()
            let boxRect = NSRect(x: 0, y: (height - boxHeight) / 2, width: boxWidth, height: boxHeight)
            NSBezierPath(roundedRect: boxRect, xRadius: 5, yRadius: 5).fill()

            let maxBarHeight: CGFloat = 11
            let baseY = (height - maxBarHeight) / 2
            var barX = (boxWidth - innerWidth) / 2
            for bar in bars {
                QuotaColors.labelTint(0.18).setFill()
                let trackRect = NSRect(x: barX, y: baseY, width: barWidth, height: maxBarHeight)
                NSBezierPath(roundedRect: trackRect, xRadius: 1.2, yRadius: 1.2).fill()

                tint(bar.level).setFill()
                let fillHeight = max(2.5, round(maxBarHeight * bar.pct))
                let fillRect = NSRect(x: barX, y: baseY, width: barWidth, height: fillHeight)
                NSBezierPath(roundedRect: fillRect, xRadius: 1.2, yRadius: 1.2).fill()
                barX += barWidth + gap
            }
            if model.refreshFailed {
                let mark = NSAttributedString(string: failedMark, attributes: [.font: labelFont, .foregroundColor: NSColor.systemRed])
                mark.draw(at: NSPoint(x: boxWidth + 3, y: (height - mark.size().height) / 2))
            }
            return true
        }
        image.isTemplate = false
        return image
    }

    static func barImage(_ model: QuotaModel, style: BarStyle) -> NSImage {
        if style == .icon {
            return iconImage(model)
        }
        let compact = style == .compact
        let height: CGFloat = 22
        let boxHeight: CGFloat = 18
        let inset: CGFloat = compact ? 5 : 6
        let gap: CGFloat = 4
        let pillRuns: [[Run]]
        if compact {
            pillRuns = model.pills.isEmpty ? [] : [compactRuns(model.pills)]
        } else {
            pillRuns = model.pills.map { runs(for: $0, now: model.now) }
        }
        let widths = pillRuns.map { runList in
            2 * inset + runList.reduce(0) { $0 + $1.gap + width($1.text, $1.font) }
        }
        let unavailableText = model.unavailable.map { "\($0) ?" }.joined(separator: "  ")
        var totalWidth = widths.reduce(0, +) + CGFloat(max(0, widths.count - 1)) * gap
        if !unavailableText.isEmpty {
            totalWidth += (totalWidth > 0 ? gap : 0) + width(unavailableText, labelFont)
        }
        if model.refreshFailed {
            totalWidth += (totalWidth > 0 ? gap : 0) + width(failedMark, labelFont)
        }

        let image = NSImage(size: NSSize(width: max(totalWidth, 1), height: height), flipped: false) { _ in
            func draw(_ string: String, _ font: NSFont, _ color: NSColor, at posX: CGFloat, raise: CGFloat = 0) -> CGFloat {
                let text = NSAttributedString(string: string, attributes: [.font: font, .foregroundColor: color])
                text.draw(at: NSPoint(x: posX, y: (height - text.size().height) / 2 + raise))
                return ceil(text.size().width)
            }

            var currentX: CGFloat = 0
            for (index, runList) in pillRuns.enumerated() {
                if index > 0 {
                    currentX += gap
                }
                NSColor.labelColor.withAlphaComponent(0.13).setFill()
                let boxRect = NSRect(x: currentX, y: (height - boxHeight) / 2, width: widths[index], height: boxHeight)
                NSBezierPath(roundedRect: boxRect, xRadius: 5, yRadius: 5).fill()

                var cursorX = currentX + inset
                for run in runList {
                    cursorX += run.gap
                    cursorX += draw(run.text, run.font, run.color, at: cursorX, raise: run.raise)
                }
                currentX += widths[index]
            }
            if !unavailableText.isEmpty {
                if currentX > 0 {
                    currentX += gap
                }
                currentX += draw(unavailableText, labelFont, .systemRed, at: currentX)
            }
            if model.refreshFailed {
                if currentX > 0 {
                    currentX += gap
                }
                _ = draw(failedMark, labelFont, .systemRed, at: currentX)
            }
            return true
        }
        image.isTemplate = false
        return image
    }

    static func fallbackTitle(_ model: QuotaModel, loaded: Bool) -> String? {
        if !loaded && model.accounts.isEmpty {
            return model.refreshFailed ? "AI ⚠" : "AI …"
        }
        if model.pills.isEmpty && model.unavailable.isEmpty {
            return model.refreshFailed ? "AI ⚠" : "AI –"
        }
        return nil
    }

    static func summary(_ model: QuotaModel, style: BarStyle = .full, loaded: Bool = true) -> String {
        if let fallback = fallbackTitle(model, loaded: loaded) {
            return fallback
        }
        var tail: [String] = []
        if !model.unavailable.isEmpty {
            tail.append(model.unavailable.map { "\($0) ?" }.joined(separator: " · "))
        }
        if model.refreshFailed {
            tail.append("refresh failed")
        }
        if style == .icon {
            let names = model.pills.map { "\($0.label)\($0.stale ? "!" : "")" }
            let iconBody = "icon(" + (names.isEmpty ? "empty" : names.joined(separator: ",")) + ")"
            return ([iconBody] + tail).joined(separator: " · ")
        }

        let body = model.pills.map { pill -> String in
            let pools = pill.pools.compactMap { pool -> String? in
                let tag = style == .compact ? "" : (pool.tag ?? "")
                if let credits = pool.credits {
                    let back = style == .compact ? "" : QuotaFormat.timeLeft(pool.weekly?.resetsAt, now: model.now)
                    return back.isEmpty ? "\(tag)\(credits.spokenText)" : "\(tag)\(credits.spokenText) \(back)"
                }
                if style == .compact {
                    guard let gauge = pool.weekly ?? pool.short else {
                        return nil
                    }
                    if gauge.exhausted {
                        return QuotaSymbols.skull
                    }
                    let mark = gauge.expiring ? QuotaSymbols.expiring : ""
                    return "\(Int(gauge.pct.rounded(.down)))" + mark
                }
                if let weekly = pool.weekly, weekly.exhausted {
                    return "\(tag)\(QuotaSymbols.skull)\(QuotaFormat.timeLeft(weekly.resetsAt, now: model.now))"
                }
                var values: [String] = []
                if let shortGauge = pool.short {
                    values.append(shortGauge.exhausted ? QuotaSymbols.skull : "\(Int(shortGauge.pct.rounded(.down)))")
                }
                if let weekly = pool.weekly {
                    let left = weekly.awaitingRefresh ? "now" : QuotaFormat.timeLeft(weekly.resetsAt, now: model.now)
                    let timeSuffix = left.isEmpty ? "" : " \(left)"
                    let mark = weekly.expiring ? QuotaSymbols.expiring : ""
                    values.append("\(Int(weekly.pct.rounded(.down)))\(timeSuffix)" + mark)
                }
                return tag + values.joined(separator: "\u{00B7}")
            }
            let separator = style == .compact ? "\u{00B7}" : " "
            let staleMark = pill.stale ? "!" : ""
            return "\(pill.label) \(pools.joined(separator: separator))\(staleMark)"
        }
        return (body + tail).joined(separator: style == .compact ? " " : " · ")
    }

    static func hoverTooltip(_ model: QuotaModel, accountSummary: (AccountView) -> String) -> String {
        var lines = [summary(model, style: .full)]
        for account in model.accounts {
            let line = accountSummary(account)
            if !line.isEmpty {
                lines.append("\(account.label): \(line)")
            }
        }
        if let top = model.lanes.first(where: { $0.status == "available" || $0.status == "credits" }) {
            let points = top.surplusPts.map { String(format: " (%+d pts)", $0) } ?? ""
            lines.append("Spend next: \(top.label)" + points)
        }
        return lines.joined(separator: "\n")
    }

    static func renderPNG(_ model: QuotaModel, style: BarStyle, light: Bool, to path: String) -> Bool {
        let image: NSImage
        if let fallback = fallbackTitle(model, loaded: true) {
            let font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
            let boxWidth = max(24, ceil(NSAttributedString(string: fallback, attributes: [.font: font]).size().width) + 8)
            image = NSImage(size: NSSize(width: boxWidth, height: 22), flipped: false) { _ in
                let attributed = NSAttributedString(string: fallback, attributes: [.font: font, .foregroundColor: NSColor.labelColor])
                attributed.draw(at: NSPoint(x: 4, y: (22 - attributed.size().height) / 2))
                return true
            }
        } else {
            image = barImage(model, style: style)
        }

        guard
            let appearance = NSAppearance(named: light ? .aqua : .darkAqua),
            let bitmap = NSBitmapImageRep(
                bitmapDataPlanes: nil,
                pixelsWide: max(1, Int(image.size.width * 2)),
                pixelsHigh: max(1, Int(image.size.height * 2)),
                bitsPerSample: 8,
                samplesPerPixel: 4,
                hasAlpha: true,
                isPlanar: false,
                colorSpaceName: .deviceRGB,
                bytesPerRow: 0,
                bitsPerPixel: 0
            )
        else {
            return false
        }

        bitmap.size = image.size
        appearance.performAsCurrentDrawingAppearance {
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
            let background = light ? NSColor(white: 0.93, alpha: 1) : NSColor(white: 0.16, alpha: 1)
            background.setFill()
            NSRect(origin: .zero, size: image.size).fill()
            image.draw(in: NSRect(origin: .zero, size: image.size))
            NSGraphicsContext.restoreGraphicsState()
        }

        guard let pngData = bitmap.representation(using: .png, properties: [:]) else {
            return false
        }
        return (try? pngData.write(to: URL(fileURLWithPath: path))) != nil
    }
}
