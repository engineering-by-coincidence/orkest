import AppKit

// Menu bar application entry point, status item lifecycle, Herdr visibility observer and test CLI switches.

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private lazy var statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let menu = NSMenu()
    private let menuController = MenuController()
    private let fetcher: QuotaFetcher
    private let command: String
    private let refreshSeconds: TimeInterval
    private let titleFont = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
    private var report: RawReport?
    private var lastError: String?
    private var lastFetchedAt: Date?
    private var lastDuePollAt: Date?
    private var loaded = false
    private var timer: Timer?
    private var pendingMenuOpen: DispatchWorkItem?
    private var collapsed: Set<String>
    private var barStyle: BarStyle
    private var hideWhenHerdrActive: Bool

    init(readDefaults: Bool = true) {
        command = OrkCommand.resolve()
        fetcher = QuotaFetcher(command: command)
        if readDefaults {
            let defaults = UserDefaults.standard
            let configuredInterval = defaults.double(forKey: "refreshSeconds")
            refreshSeconds = configuredInterval >= 60 ? configuredInterval : 300
            collapsed = Set(defaults.stringArray(forKey: "collapsedSections") ?? [])
            barStyle = defaults.string(forKey: "barStyle").flatMap(BarStyle.init(rawValue:)) ?? .compact
            let hideSetting = defaults.object(forKey: "hideWhenHerdrActive")
            hideWhenHerdrActive = hideSetting == nil ? true : defaults.bool(forKey: "hideWhenHerdrActive")
        } else {
            refreshSeconds = 300
            collapsed = []
            barStyle = .full
            hideWhenHerdrActive = true
        }
        super.init()
        fetcher.onStateChange = { [weak self] in self?.rebuildMenu() }
        fetcher.onResult = { [weak self] mode, result in self?.handleResult(mode: mode, result: result) }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        statusItem.button?.attributedTitle = NSAttributedString(string: "AI …", attributes: [.font: titleFont])
        menu.delegate = self
        menu.autoenablesItems = false
        statusItem.button?.target = self
        statusItem.button?.action = #selector(statusClicked)
        statusItem.button?.sendAction(on: [.leftMouseUp, .rightMouseUp])
        rebuildMenu()
        updateStatusItemVisibility()
        fetcher.requestThenDue(.cached)
        timer = Timer.scheduledTimer(withTimeInterval: refreshSeconds, repeats: true) { [weak self] _ in
            self?.fetcher.request(.due)
        }
        let workspaceCenter = NSWorkspace.shared.notificationCenter
        workspaceCenter.addObserver(self, selector: #selector(didWake), name: NSWorkspace.didWakeNotification, object: nil)
        let appNotifications = [
            NSWorkspace.didActivateApplicationNotification,
            NSWorkspace.didHideApplicationNotification,
            NSWorkspace.didTerminateApplicationNotification,
        ]
        for notificationName in appNotifications {
            workspaceCenter.addObserver(self, selector: #selector(frontmostAppChanged(_:)), name: notificationName, object: nil)
        }
    }

    private func handleResult(mode: FetchMode, result: Result<RawReport, RunError>) {
        let now = Date()
        loaded = true
        if mode != .cached {
            lastDuePollAt = now
        }
        switch result {
        case .success(let value):
            report = value
            lastError = nil
            lastFetchedAt = now
        case .failure(let error):
            lastError = error.message
        }
        updateTitle()
        rebuildMenu()
    }

    @objc private func didWake() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 10) { [weak self] in
            self?.fetcher.request(.due)
        }
    }

    static func shouldHideStatusItem(enabled: Bool, bundleId: String?, localizedName: String?) -> Bool {
        guard enabled else {
            return false
        }
        return bundleId == "dev.herdr.app" || localizedName?.caseInsensitiveCompare("Herdr") == .orderedSame
    }

    static func needsMenuOpenRefresh(lastPoll: Date?, accounts: [RawAccount], refreshSeconds: TimeInterval, now: Date) -> Bool {
        guard let lastPoll else {
            return true
        }
        if now.timeIntervalSince(lastPoll) >= refreshSeconds {
            return true
        }
        if now.timeIntervalSince(lastPoll) < 60 {
            return false
        }
        let readDates = accounts.compactMap { $0.read.map { Date(timeIntervalSince1970: TimeInterval($0)) } }
        guard let oldestRead = readDates.min() else {
            return true
        }
        return now.timeIntervalSince(oldestRead) >= refreshSeconds
    }

    private func updateStatusItemVisibility(frontmost: NSRunningApplication? = NSWorkspace.shared.frontmostApplication) {
        let visible = !AppDelegate.shouldHideStatusItem(
            enabled: hideWhenHerdrActive,
            bundleId: frontmost?.bundleIdentifier,
            localizedName: frontmost?.localizedName
        )
        if statusItem.isVisible != visible {
            if !visible {
                pendingMenuOpen?.cancel()
                pendingMenuOpen = nil
                menu.cancelTrackingWithoutAnimation()
            }
            statusItem.isVisible = visible
        }
    }

    @objc private func frontmostAppChanged(_ notification: Notification) {
        let activatedApp = notification.name == NSWorkspace.didActivateApplicationNotification
            ? (notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication)
            : nil
        updateStatusItemVisibility(frontmost: activatedApp ?? NSWorkspace.shared.frontmostApplication)
    }

    func menuWillOpen(_ menu: NSMenu) {
        rebuildMenu()
        let accounts = report?.accounts ?? []
        if AppDelegate.needsMenuOpenRefresh(lastPoll: lastDuePollAt, accounts: accounts, refreshSeconds: refreshSeconds, now: Date()) {
            fetcher.request(.due)
        }
    }

    private func currentModel(now: Date = Date()) -> QuotaModel {
        QuotaModel.build(report: report, lastError: lastError, fetchedAt: lastFetchedAt, now: now)
    }

    private func updateTitle() {
        guard let button = statusItem.button else {
            return
        }
        let model = currentModel()
        if let fallback = TitleRenderer.fallbackTitle(model, loaded: loaded) {
            button.image = nil
            button.attributedTitle = NSAttributedString(string: fallback, attributes: [.font: titleFont])
            button.toolTip = lastError ?? (loaded ? "No quota accounts" : nil)
            return
        }
        button.attributedTitle = NSAttributedString(string: "")
        button.image = TitleRenderer.barImage(model, style: barStyle)
        button.imagePosition = .imageOnly
        button.setAccessibilityLabel("Remaining quota: " + TitleRenderer.summary(model, style: .full, loaded: loaded))
        button.toolTip = TitleRenderer.hoverTooltip(model) { [menuController] account in
            menuController.accountSummary(account, now: model.now).string
        }
    }

    private func menuActions(persist: Bool = true) -> MenuActions {
        MenuActions(
            target: self,
            noop: #selector(noop),
            selectStyle: #selector(selectBarStyle(_:)),
            toggleHideHerdr: #selector(toggleHideWhenHerdrActive),
            refreshNow: #selector(refreshNow),
            quit: #selector(quit),
            onToggleSection: { [weak self] key in self?.toggleSection(key, persist: persist) }
        )
    }

    private func rebuildMenu(model: QuotaModel? = nil, persist: Bool = true) {
        menuController.rebuild(
            menu: menu,
            model: model ?? currentModel(),
            loaded: loaded,
            refreshing: fetcher.isRunning,
            barStyle: barStyle,
            hideWhenHerdrActive: hideWhenHerdrActive,
            collapsed: collapsed,
            actions: menuActions(persist: persist)
        )
    }

    private func toggleSection(_ key: String, persist: Bool) {
        if collapsed.remove(key) == nil {
            collapsed.insert(key)
        }
        if persist {
            UserDefaults.standard.set(collapsed.sorted(), forKey: "collapsedSections")
        }
        menuController.applySection(key, collapsed: collapsed)
    }

    @objc private func noop() {}

    @objc private func refreshNow() {
        fetcher.request(.refresh)
    }

    @objc private func quit() {
        NSApp.terminate(nil)
    }

    @objc private func statusClicked() {
        pendingMenuOpen?.cancel()
        pendingMenuOpen = nil
        guard let event = NSApp.currentEvent, event.type != .rightMouseUp else {
            openMenu()
            return
        }
        if event.clickCount >= 2 {
            applyBarStyle(barStyle.next)
            return
        }
        let openTask = DispatchWorkItem { [weak self] in self?.openMenu() }
        pendingMenuOpen = openTask
        DispatchQueue.main.asyncAfter(deadline: .now() + NSEvent.doubleClickInterval, execute: openTask)
    }

    private func openMenu() {
        pendingMenuOpen = nil
        statusItem.menu = menu
        statusItem.button?.performClick(nil)
        statusItem.menu = nil
    }

    private func applyBarStyle(_ style: BarStyle) {
        barStyle = style
        UserDefaults.standard.set(style.rawValue, forKey: "barStyle")
        updateTitle()
        rebuildMenu()
    }

    @objc private func selectBarStyle(_ sender: NSMenuItem) {
        if let rawValue = sender.representedObject as? String, let style = BarStyle(rawValue: rawValue) {
            applyBarStyle(style)
        }
    }

    @objc private func toggleHideWhenHerdrActive() {
        hideWhenHerdrActive.toggle()
        UserDefaults.standard.set(hideWhenHerdrActive, forKey: "hideWhenHerdrActive")
        updateStatusItemVisibility()
        rebuildMenu()
    }

    private func loadOnceForCLI() -> QuotaModel {
        loaded = true
        switch OrkCommand.runOffMain(command, mode: .due) {
        case .success(let value):
            report = value
            lastError = nil
            lastFetchedAt = Date()
        case .failure(let error):
            lastError = error.message
        }
        return currentModel()
    }

    func renderTitleCLI(to path: String, light: Bool, style: BarStyle) -> Bool {
        let model = loadOnceForCLI()
        let rendered = TitleRenderer.renderPNG(model, style: style, light: light, to: path)
        print("TITLE: " + TitleRenderer.summary(model, style: style, loaded: true))
        return rendered
    }

    func dumpMenuCLI(style: BarStyle, collapse: String?) {
        barStyle = style
        let model = loadOnceForCLI()
        if let collapse {
            if collapse == "all" {
                collapsed = Set(model.accounts.map { "account:\($0.id)" } + ["ranking"])
            } else {
                collapsed = Set(collapse.split(separator: ",").map(String.init))
            }
        }
        rebuildMenu(model: model, persist: false)
        print("TITLE: " + TitleRenderer.summary(model, style: style, loaded: true))
        for item in menu.items where !item.isHidden {
            print(item.isSeparatorItem ? "────" : item.title)
        }
    }

    func selfTestLifecycleCLI() -> Bool {
        guard
            AppDelegate.shouldHideStatusItem(enabled: true, bundleId: "dev.herdr.app", localizedName: "Other"),
            AppDelegate.shouldHideStatusItem(enabled: true, bundleId: "other.app", localizedName: "herdr"),
            !AppDelegate.shouldHideStatusItem(enabled: false, bundleId: "dev.herdr.app", localizedName: "Herdr"),
            !AppDelegate.shouldHideStatusItem(enabled: true, bundleId: "com.apple.Terminal", localizedName: "Terminal")
        else {
            return false
        }
        let now = Date()
        func sampleAccount(ageSeconds: TimeInterval) -> RawAccount {
            RawAccount(
                harness: "codex",
                account: "/c",
                name: "Codex",
                plan: nil,
                read: UInt64(now.timeIntervalSince1970 - ageSeconds),
                problem: nil,
                pools: [],
                credits: nil,
                banked_resets: nil
            )
        }
        let recentPoll = now.addingTimeInterval(-120)
        let fresh = sampleAccount(ageSeconds: 30)
        let stale = sampleAccount(ageSeconds: 400)
        guard
            !AppDelegate.needsMenuOpenRefresh(lastPoll: recentPoll, accounts: [fresh], refreshSeconds: 300, now: now),
            AppDelegate.needsMenuOpenRefresh(lastPoll: recentPoll, accounts: [stale], refreshSeconds: 300, now: now)
        else {
            return false
        }
        var seen: [FetchMode] = []
        fetcher.onResult = { [weak self] mode, result in
            seen.append(mode)
            self?.handleResult(mode: mode, result: result)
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

private func cliStyle(_ arguments: [String]) -> BarStyle {
    if arguments.contains("--icon") {
        return .icon
    }
    return arguments.contains("--compact") ? .compact : .full
}

let cliArguments = CommandLine.arguments
if cliArguments.contains("--self-test") || cliArguments.contains("--render-title") || cliArguments.contains("--dump-menu") {
    let cliDelegate = AppDelegate(readDefaults: false)
    if cliArguments.contains("--self-test") {
        exit(cliDelegate.selfTestLifecycleCLI() ? 0 : 1)
    }
    if let flagIndex = cliArguments.firstIndex(of: "--render-title"), flagIndex + 1 < cliArguments.count {
        let rendered = cliDelegate.renderTitleCLI(
            to: cliArguments[flagIndex + 1],
            light: cliArguments.contains("--light"),
            style: cliStyle(cliArguments)
        )
        exit(rendered ? 0 : 1)
    }
    let collapseIndex = cliArguments.firstIndex(of: "--collapse")
    let collapseArg = collapseIndex.flatMap { $0 + 1 < cliArguments.count ? cliArguments[$0 + 1] : nil }
    cliDelegate.dumpMenuCLI(style: cliStyle(cliArguments), collapse: collapseArg)
    exit(0)
}

let application = NSApplication.shared
let appDelegate = AppDelegate()
application.delegate = appDelegate
application.setActivationPolicy(.accessory)
application.run()
