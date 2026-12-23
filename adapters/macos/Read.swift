import Foundation

// Runs `ork quota --json` off the main thread, one invocation at a time, with a hard deadline.

enum FetchMode: Int, Comparable {
    case cached = 0
    case due = 1
    case refresh = 2

    static func < (lhs: FetchMode, rhs: FetchMode) -> Bool {
        lhs.rawValue < rhs.rawValue
    }

    var arguments: [String] {
        switch self {
        case .cached:
            return ["quota", "--json", "--cached"]
        case .due:
            return ["quota", "--json"]
        case .refresh:
            return ["quota", "--json", "--refresh"]
        }
    }
}

struct RunError: Error {
    let message: String
}

struct RawReport: Decodable {
    let accounts: [RawAccount]
}

struct RawPool: Decodable {
    let name: String?
    let windows: [RawWindow]
}

struct RawWindow: Decodable {
    let name: String
    let minutes: UInt32?
    let left: Double
    let resets: UInt64?
    let pace: Double?
}

struct RawCreditPart: Decodable {
    let name: String
    let left: Double
    let expires: UInt64?
}

struct RawCredits: Decodable {
    let left: Double?
    let spent: Double?
    let spent_month: Double?
    let currency: String?
    let unlimited: Bool
    let resets: UInt64?
    let parts: [RawCreditPart]?
}

struct RawAccount: Decodable {
    let harness: String
    let account: String
    let name: String
    let plan: String?
    let read: UInt64?
    let problem: String?
    let pools: [RawPool]
    let credits: RawCredits?
    let banked_resets: UInt64?
}

enum OrkCommand {
    private static let defaultBinaries = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]

    static func resolve(
        arguments: [String] = CommandLine.arguments,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        info: [String: Any] = Bundle.main.infoDictionary ?? [:]
    ) -> String {
        if let flagIndex = arguments.firstIndex(of: "--ork"), flagIndex + 1 < arguments.count {
            let candidate = arguments[flagIndex + 1].trimmingCharacters(in: .whitespacesAndNewlines)
            if !candidate.isEmpty {
                return candidate
            }
        }
        for raw in [environment["ORK_COMMAND"], info["OrkCommand"] as? String] {
            if let candidate = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !candidate.isEmpty {
                return candidate
            }
        }
        let homeBin = "\(NSHomeDirectory())/.local/bin"
        let pathEntries = (environment["PATH"] ?? "").split(separator: ":").map(String.init)
        for directory in ([homeBin] + defaultBinaries + pathEntries) where !directory.isEmpty {
            let candidate = "\(directory)/ork"
            if FileManager.default.isExecutableFile(atPath: candidate) {
                return candidate
            }
        }
        return "\(homeBin)/ork"
    }

    static func timeoutSeconds(environment: [String: String] = ProcessInfo.processInfo.environment) -> TimeInterval {
        if let raw = environment["ORK_QUOTA_TIMEOUT"], let seconds = Double(raw), seconds > 0 {
            return seconds
        }
        return 180
    }

    static func run(_ command: String, mode: FetchMode, timeout: TimeInterval = timeoutSeconds()) -> Result<RawReport, RunError> {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: command)
        process.arguments = mode.arguments

        var environment = ProcessInfo.processInfo.environment
        let extraPaths = ["\(NSHomeDirectory())/.local/bin"] + defaultBinaries + ["/usr/sbin", "/sbin"]
        environment["PATH"] = (extraPaths + [environment["PATH"] ?? ""]).joined(separator: ":")
        environment["NO_COLOR"] = "1"
        process.environment = environment
        process.standardInput = FileHandle.nullDevice

        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        let lock = NSLock()
        var stdoutData = Data()
        var stderrData = Data()
        let ioGroup = DispatchGroup()

        for (pipe, isStdout) in [(stdoutPipe, true), (stderrPipe, false)] {
            ioGroup.enter()
            pipe.fileHandleForReading.readabilityHandler = { handle in
                let chunk = handle.availableData
                if chunk.isEmpty {
                    handle.readabilityHandler = nil
                    ioGroup.leave()
                    return
                }
                lock.lock()
                if isStdout {
                    stdoutData.append(chunk)
                } else {
                    stderrData.append(chunk)
                }
                lock.unlock()
            }
        }

        let finished = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in finished.signal() }
        let clearHandlers = {
            stdoutPipe.fileHandleForReading.readabilityHandler = nil
            stderrPipe.fileHandleForReading.readabilityHandler = nil
        }

        do {
            try process.run()
        } catch {
            clearHandlers()
            return .failure(RunError(message: "cannot run \(command): \(error.localizedDescription)"))
        }

        if finished.wait(timeout: .now() + timeout) == .timedOut {
            clearHandlers()
            if process.isRunning {
                process.terminate()
                kill(process.processIdentifier, SIGKILL)
            }
            return .failure(RunError(message: "ork did not finish within \(max(1, Int(timeout.rounded())))s"))
        }

        _ = ioGroup.wait(timeout: .now() + 0.2)
        clearHandlers()

        if process.terminationReason == .uncaughtSignal {
            return .failure(RunError(message: "ork terminated with signal \(process.terminationStatus)"))
        }
        if process.terminationStatus != 0 {
            lock.lock()
            let errorBytes = stderrData
            lock.unlock()
            let detail = String(data: errorBytes, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return .failure(RunError(message: detail.isEmpty ? "ork exited \(process.terminationStatus)" : detail))
        }

        lock.lock()
        let outputBytes = stdoutData
        lock.unlock()
        guard let report = try? JSONDecoder().decode(RawReport.self, from: outputBytes) else {
            return .failure(RunError(message: "could not parse ork quota output"))
        }
        return .success(report)
    }

    static func runOffMain(_ command: String, mode: FetchMode) -> Result<RawReport, RunError> {
        let gate = DispatchSemaphore(value: 0)
        var outcome: Result<RawReport, RunError> = .failure(RunError(message: "did not run"))
        DispatchQueue.global(qos: .utility).async {
            outcome = run(command, mode: mode)
            gate.signal()
        }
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

    init(command: String) {
        self.command = command
    }

    func request(_ mode: FetchMode) {
        if isRunning {
            if let existing = queued, mode > existing {
                queued = mode
            } else if queued == nil, mode > .due {
                queued = mode
            }
            return
        }
        start(mode)
    }

    func requestThenDue(_ initial: FetchMode) {
        queued = .due
        start(initial)
    }

    private func start(_ mode: FetchMode) {
        isRunning = true
        onStateChange?()
        let executable = command
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let result = OrkCommand.run(executable, mode: mode)
            DispatchQueue.main.async {
                guard let self else {
                    return
                }
                self.isRunning = false
                self.onResult?(mode, result)
                if let next = self.queued {
                    self.queued = nil
                    self.start(next)
                }
            }
        }
    }
}
