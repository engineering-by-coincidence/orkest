import AppKit

// Menu bar application entry point, status item lifecycle, Herdr visibility observer and test CLI switches.

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private lazy var statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let menu = NSMenu(), menuController = MenuController(), fetcher: QuotaFetcher, command: String
    private let refreshSeconds: TimeInterval, titleFont = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
    private var report: RawReport?, lastError: String?, lastFetchedAt: Date?, lastDuePollAt: Date?, loaded = false
    private var timer: Timer?, pendingMenuOpen: DispatchWorkItem?
    private var collapsed: Set<String>, barStyle: BarStyle, hideWhenHerdrActive: Bool

    init(readDefaults: Bool = true) {
        command = OrkCommand.resolve(); fetcher = QuotaFetcher(command: command)
        if readDefaults {
            let d = UserDefaults.standard, cfg = d.double(forKey: "refreshSeconds")
            refreshSeconds = cfg >= 60 ? cfg : 300
            collapsed = Set(d.stringArray(forKey: "collapsedSections") ?? [])
            barStyle = d.string(forKey: "barStyle").flatMap(BarStyle.init(rawValue:)) ?? .compact
            hideWhenHerdrActive = d.object(forKey: "hideWhenHerdrActive") == nil ? true : d.bool(forKey: "hideWhenHerdrActive")
        } else {
            refreshSeconds = 300; collapsed = []; barStyle = .full; hideWhenHerdrActive = true
        }
        super.init()
        fetcher.onStateChange = { [weak self] in self?.rebuildMenu() }
        fetcher.onResult = { [weak self] mode, res in self?.handleResult(mode: mode, result: res) }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        statusItem.button?.attributedTitle = NSAttributedString(string: "AI …", attributes: [.font: titleFont])
        menu.delegate = self; menu.autoenablesItems = false
        statusItem.button?.target = self; statusItem.button?.action = #selector(statusClicked)
        statusItem.button?.sendAction(on: [.leftMouseUp, .rightMouseUp])
        rebuildMenu(); updateStatusItemVisibility()
        fetcher.requestThenDue(.cached)
        timer = Timer.scheduledTimer(withTimeInterval: refreshSeconds, repeats: true) { [weak self] _ in self?.fetcher.request(.due) }
        let ws = NSWorkspace.shared.notificationCenter
        ws.addObserver(self, selector: #selector(didWake), name: NSWorkspace.didWakeNotification, object: nil)
        for name in [NSWorkspace.didActivateApplicationNotification, NSWorkspace.didHideApplicationNotification, NSWorkspace.didTerminateApplicationNotification] {
            ws.addObserver(self, selector: #selector(frontmostAppChanged(_:)), name: name, object: nil)
        }
    }

    private func handleResult(mode: FetchMode, result: Result<RawReport, RunError>) {
        let now = Date(); loaded = true
        if mode != .cached { lastDuePollAt = now }
        switch result {
        case .success(let val): report = val; lastError = nil; lastFetchedAt = now
        case .failure(let err): lastError = err.message
        }
        updateTitle(); rebuildMenu()
    }

    @objc private func didWake() { DispatchQueue.main.asyncAfter(deadline: .now() + 10) { [weak self] in self?.fetcher.request(.due) } }

    static func shouldHideStatusItem(enabled: Bool, bundleId: String?, localizedName: String?) -> Bool {
        guard enabled else { return false }
        return bundleId == "dev.herdr.app" || localizedName?.caseInsensitiveCompare("Herdr") == .orderedSame
    }

    static func needsMenuOpenRefresh(lastPoll: Date?, accounts: [RawAccount], refreshSeconds: TimeInterval, now: Date) -> Bool {
        guard let last = lastPoll else { return true }
        if now.timeIntervalSince(last) >= refreshSeconds { return true }
        if now.timeIntervalSince(last) < 60 { return false }
        guard let oldest = accounts.compactMap({ $0.read.map { Date(timeIntervalSince1970: TimeInterval($0)) } }).min() else { return true }
        return now.timeIntervalSince(oldest) >= refreshSeconds
    }

    private func updateStatusItemVisibility(frontmost: NSRunningApplication? = NSWorkspace.shared.frontmostApplication) {
        let visible = !AppDelegate.shouldHideStatusItem(enabled: hideWhenHerdrActive, bundleId: frontmost?.bundleIdentifier, localizedName: frontmost?.localizedName)
        if statusItem.isVisible != visible {
            if !visible { pendingMenuOpen?.cancel(); pendingMenuOpen = nil; menu.cancelTrackingWithoutAnimation() }
            statusItem.isVisible = visible
        }
    }

    @objc private func frontmostAppChanged(_ notification: Notification) {
        let active = notification.name == NSWorkspace.didActivateApplicationNotification
            ? (notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication) : nil
        updateStatusItemVisibility(frontmost: active ?? NSWorkspace.shared.frontmostApplication)
    }

    func menuWillOpen(_ menu: NSMenu) {
        rebuildMenu()
        if AppDelegate.needsMenuOpenRefresh(lastPoll: lastDuePollAt, accounts: report?.accounts ?? [], refreshSeconds: refreshSeconds, now: Date()) {
            fetcher.request(.due)
        }
    }

    private func currentModel(now: Date = Date()) -> QuotaModel { QuotaModel.build(report: report, lastError: lastError, fetchedAt: lastFetchedAt, now: now) }

    private func updateTitle() {
        guard let btn = statusItem.button else { return }
        let model = currentModel()
        if let fb = TitleRenderer.fallbackTitle(model, loaded: loaded) {
            btn.image = nil; btn.attributedTitle = NSAttributedString(string: fb, attributes: [.font: titleFont])
            btn.toolTip = lastError ?? (loaded ? "No quota accounts" : nil); return
        }
        btn.attributedTitle = NSAttributedString(string: ""); btn.image = TitleRenderer.barImage(model, style: barStyle); btn.imagePosition = .imageOnly
        btn.setAccessibilityLabel("Remaining quota: " + TitleRenderer.summary(model, style: .full, loaded: loaded))
        btn.toolTip = TitleRenderer.hoverTooltip(model) { [menuController] in menuController.accountSummary($0, now: model.now).string }
    }

    private func menuActions(persist: Bool = true) -> MenuActions {
        MenuActions(target: self, noop: #selector(noop), selectStyle: #selector(selectBarStyle(_:)), toggleHideHerdr: #selector(toggleHideWhenHerdrActive), refreshNow: #selector(refreshNow), quit: #selector(quit), onToggleSection: { [weak self] key in self?.toggleSection(key, persist: persist) })
    }

    private func rebuildMenu(persist: Bool = true) {
        menuController.rebuild(menu: menu, model: currentModel(), loaded: loaded, refreshing: fetcher.isRunning, barStyle: barStyle, hideWhenHerdrActive: hideWhenHerdrActive, collapsed: collapsed, actions: menuActions(persist: persist))
    }

    private func toggleSection(_ key: String, persist: Bool) {
        if collapsed.remove(key) == nil { collapsed.insert(key) }
        if persist { UserDefaults.standard.set(collapsed.sorted(), forKey: "collapsedSections") }
        menuController.applySection(key, collapsed: collapsed)
    }

    @objc private func noop() {}
    @objc private func refreshNow() { fetcher.request(.refresh) }
    @objc private func quit() { NSApp.terminate(nil) }

    @objc private func statusClicked() {
        pendingMenuOpen?.cancel(); pendingMenuOpen = nil
        guard let ev = NSApp.currentEvent, ev.type != .rightMouseUp else { return openMenu() }
        if ev.clickCount >= 2 { return applyBarStyle(barStyle.next) }
        let open = DispatchWorkItem { [weak self] in self?.openMenu() }
        pendingMenuOpen = open; DispatchQueue.main.asyncAfter(deadline: .now() + NSEvent.doubleClickInterval, execute: open)
    }

    private func openMenu() { pendingMenuOpen = nil; statusItem.menu = menu; statusItem.button?.performClick(nil); statusItem.menu = nil }
    private func applyBarStyle(_ style: BarStyle) { barStyle = style; UserDefaults.standard.set(style.rawValue, forKey: "barStyle"); updateTitle(); rebuildMenu() }
    @objc private func selectBarStyle(_ sender: NSMenuItem) { if let raw = sender.representedObject as? String, let s = BarStyle(rawValue: raw) { applyBarStyle(s) } }
    @objc private func toggleHideWhenHerdrActive() { hideWhenHerdrActive.toggle(); UserDefaults.standard.set(hideWhenHerdrActive, forKey: "hideWhenHerdrActive"); updateStatusItemVisibility(); rebuildMenu() }

    private func loadOnceForCLI() -> QuotaModel {
        loaded = true
        switch OrkCommand.runOffMain(command, mode: .due) {
        case .success(let val): report = val; lastError = nil; lastFetchedAt = Date()
        case .failure(let err): lastError = err.message
        }
        return currentModel()
    }

    func renderTitleCLI(to path: String, light: Bool, style: BarStyle) -> Bool {
        let model = loadOnceForCLI(), ok = TitleRenderer.renderPNG(model, style: style, light: light, to: path)
        print("TITLE: " + TitleRenderer.summary(model, style: style, loaded: true)); return ok
    }

    func dumpMenuCLI(style: BarStyle, collapse: String?) {
        barStyle = style; let model = loadOnceForCLI()
        if let collapse {
            collapsed = collapse == "all" ? Set(model.accounts.map { "account:\($0.id)" } + ["ranking"]) : Set(collapse.split(separator: ",").map(String.init))
        }
        menuController.rebuild(menu: menu, model: model, loaded: true, refreshing: false, barStyle: barStyle, hideWhenHerdrActive: hideWhenHerdrActive, collapsed: collapsed, actions: menuActions(persist: false))
        print("TITLE: " + TitleRenderer.summary(model, style: style, loaded: true))
        for item in menu.items where !item.isHidden { print(item.isSeparatorItem ? "────" : item.title) }
    }
    func selfTestLifecycleCLI() -> Bool {
        guard AppDelegate.shouldHideStatusItem(enabled: true, bundleId: "dev.herdr.app", localizedName: "Other"),
              AppDelegate.shouldHideStatusItem(enabled: true, bundleId: "other.app", localizedName: "herdr"),
              !AppDelegate.shouldHideStatusItem(enabled: false, bundleId: "dev.herdr.app", localizedName: "Herdr"),
              !AppDelegate.shouldHideStatusItem(enabled: true, bundleId: "com.apple.Terminal", localizedName: "Terminal")
        else { return false }
        let now = Date()
        let freshAcc = RawAccount(harness: "codex", account: "/c", name: "Codex", plan: nil, read: UInt64(now.timeIntervalSince1970 - 30), problem: nil, pools: [], credits: nil, banked_resets: nil)
        let staleAcc = RawAccount(harness: "codex", account: "/c", name: "Codex", plan: nil, read: UInt64(now.timeIntervalSince1970 - 400), problem: nil, pools: [], credits: nil, banked_resets: nil)
        guard !AppDelegate.needsMenuOpenRefresh(lastPoll: now.addingTimeInterval(-120), accounts: [freshAcc], refreshSeconds: 300, now: now),
              AppDelegate.needsMenuOpenRefresh(lastPoll: now.addingTimeInterval(-120), accounts: [staleAcc], refreshSeconds: 300, now: now)
        else { return false }
        var seen: [FetchMode] = []
        fetcher.onResult = { [weak self] mode, res in
            seen.append(mode)
            self?.handleResult(mode: mode, result: res)
        }
        fetcher.requestThenDue(.cached)
        fetcher.request(.due)
        let deadline = Date().addingTimeInterval(5)
        while (fetcher.isRunning || seen.count < 2) && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        fetcher.request(.refresh)
        while (fetcher.isRunning || seen.count < 3) && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        return withExtendedLifetime(self) { seen == [.cached, .due, .refresh] }
    }
}

private func cliStyle(_ args: [String]) -> BarStyle { args.contains("--icon") ? .icon : (args.contains("--compact") ? .compact : .full) }
let cliArgs = CommandLine.arguments
if cliArgs.contains("--self-test") || cliArgs.contains("--render-title") || cliArgs.contains("--dump-menu") {
    let cli = AppDelegate(readDefaults: false)
    if cliArgs.contains("--self-test") { exit(cli.selfTestLifecycleCLI() ? 0 : 1) }
    if let idx = cliArgs.firstIndex(of: "--render-title"), idx + 1 < cliArgs.count {
        exit(cli.renderTitleCLI(to: cliArgs[idx + 1], light: cliArgs.contains("--light"), style: cliStyle(cliArgs)) ? 0 : 1)
    }
    let col = cliArgs.firstIndex(of: "--collapse").flatMap { $0 + 1 < cliArgs.count ? cliArgs[$0 + 1] : nil }
    cli.dumpMenuCLI(style: cliStyle(cliArgs), collapse: col); exit(0)
}
let app = NSApplication.shared, delegate = AppDelegate()
app.delegate = delegate; app.setActivationPolicy(.accessory); app.run()
