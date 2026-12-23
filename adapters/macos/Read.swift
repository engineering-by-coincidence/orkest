import Foundation

// Runs `ork quota --json` off the main thread, one invocation at a time, with a hard deadline.

enum FetchMode: Int, Comparable {
    case cached = 0, due = 1, refresh = 2
    static func < (lhs: FetchMode, rhs: FetchMode) -> Bool { lhs.rawValue < rhs.rawValue }
    var arguments: [String] {
        self == .cached ? ["quota", "--json", "--cached"] : (self == .refresh ? ["quota", "--json", "--refresh"] : ["quota", "--json"])
    }
}

struct RunError: Error { let message: String }
struct RawReport: Decodable { let accounts: [RawAccount] }
struct RawPool: Decodable { let name: String?; let windows: [RawWindow] }
struct RawWindow: Decodable { let name: String; let minutes: UInt32?; let left: Double; let resets: UInt64?; let pace: Double? }
struct RawCreditPart: Decodable { let name: String; let left: Double; let expires: UInt64? }
struct RawCredits: Decodable { let left: Double?; let spent: Double?; let spent_month: Double?; let currency: String?; let unlimited: Bool; let resets: UInt64?; let parts: [RawCreditPart]? }
struct RawAccount: Decodable {
    let harness: String; let account: String; let name: String; let plan: String?
    let read: UInt64?; let problem: String?; let pools: [RawPool]; let credits: RawCredits?; let banked_resets: UInt64?
}

enum OrkCommand {
    static func resolve(
        arguments: [String] = CommandLine.arguments,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        info: [String: Any] = Bundle.main.infoDictionary ?? [:]
    ) -> String {
        if let idx = arguments.firstIndex(of: "--ork"), idx + 1 < arguments.count {
            let arg = arguments[idx + 1].trimmingCharacters(in: .whitespacesAndNewlines)
            if !arg.isEmpty { return arg }
        }
        for raw in [environment["ORK_COMMAND"], info["OrkCommand"] as? String] {
            if let t = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty { return t }
        }
        let home = NSHomeDirectory()
        let dirs = ["\(home)/.local/bin", "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
            + (environment["PATH"] ?? "").split(separator: ":").map(String.init)
        for dir in dirs where !dir.isEmpty && FileManager.default.isExecutableFile(atPath: "\(dir)/ork") { return "\(dir)/ork" }
        return "\(home)/.local/bin/ork"
    }

    static func timeoutSeconds(environment: [String: String] = ProcessInfo.processInfo.environment) -> TimeInterval {
        if let raw = environment["ORK_QUOTA_TIMEOUT"], let val = Double(raw), val > 0 { return val }
        return 180
    }

    static func run(_ command: String, mode: FetchMode, timeout: TimeInterval = timeoutSeconds()) -> Result<RawReport, RunError> {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: command)
        proc.arguments = mode.arguments
        var env = ProcessInfo.processInfo.environment
        let extra = ["\(NSHomeDirectory())/.local/bin", "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        env["PATH"] = (extra + [env["PATH"] ?? ""]).joined(separator: ":")
        env["NO_COLOR"] = "1"
        proc.environment = env
        proc.standardInput = FileHandle.nullDevice
        let outPipe = Pipe(), errPipe = Pipe()
        proc.standardOutput = outPipe; proc.standardError = errPipe

        let lock = NSLock()
        var outData = Data(), errData = Data()
        let ioGroup = DispatchGroup()
        for (pipe, isOut) in [(outPipe, true), (errPipe, false)] {
            ioGroup.enter()
            pipe.fileHandleForReading.readabilityHandler = { h in
                let chunk = h.availableData
                if chunk.isEmpty { h.readabilityHandler = nil; ioGroup.leave(); return }
                lock.lock(); if isOut { outData.append(chunk) } else { errData.append(chunk) }; lock.unlock()
            }
        }
        let done = DispatchSemaphore(value: 0)
        proc.terminationHandler = { _ in done.signal() }
        let clearHandlers = { outPipe.fileHandleForReading.readabilityHandler = nil; errPipe.fileHandleForReading.readabilityHandler = nil }
        do { try proc.run() } catch { clearHandlers(); return .failure(RunError(message: "cannot run \(command): \(error.localizedDescription)")) }
        if done.wait(timeout: .now() + timeout) == .timedOut {
            clearHandlers()
            if proc.isRunning { proc.terminate(); kill(proc.processIdentifier, SIGKILL) }
            return .failure(RunError(message: "ork did not finish within \(max(1, Int(timeout.rounded())))s"))
        }
        _ = ioGroup.wait(timeout: .now() + 0.2)
        clearHandlers()
        if proc.terminationReason == .uncaughtSignal { return .failure(RunError(message: "ork terminated with signal \(proc.terminationStatus)")) }
        if proc.terminationStatus != 0 {
            lock.lock(); let bytes = errData; lock.unlock()
            let msg = String(data: bytes, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return .failure(RunError(message: msg.isEmpty ? "ork exited \(proc.terminationStatus)" : msg))
        }
        lock.lock(); let bytes = outData; lock.unlock()
        guard let report = try? JSONDecoder().decode(RawReport.self, from: bytes) else {
            return .failure(RunError(message: "could not parse ork quota output"))
        }
        return .success(report)
    }

    static func runOffMain(_ command: String, mode: FetchMode) -> Result<RawReport, RunError> {
        let gate = DispatchSemaphore(value: 0)
        var outcome: Result<RawReport, RunError> = .failure(RunError(message: "did not run"))
        DispatchQueue.global(qos: .utility).async { outcome = run(command, mode: mode); gate.signal() }
        gate.wait()
        return outcome
    }
}

final class QuotaFetcher {
    private let command: String
    private(set) var isRunning = false
    private var queued: FetchMode?
    var onStateChange: (() -> Void)?
    var onResult: ((FetchMode, Result<RawReport, RunError>) -> Void)?
    init(command: String) { self.command = command }

    func request(_ mode: FetchMode) {
        if isRunning {
            if let q = queued { if mode > q { queued = mode } } else if mode > .due { queued = mode }
            return
        }
        start(mode)
    }

    func requestThenDue(_ initial: FetchMode) { queued = .due; start(initial) }

    private func start(_ mode: FetchMode) {
        isRunning = true; onStateChange?()
        let cmd = command
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let res = OrkCommand.run(cmd, mode: mode)
            DispatchQueue.main.async {
                guard let self else { return }
                self.isRunning = false; self.onResult?(mode, res)
                if let next = self.queued { self.queued = nil; self.start(next) }
            }
        }
    }
}
