import Foundation
@testable import MacAxKit

struct CommandWireFormat: Equatable {
    let bundleId: String?
    let value: String?
    let selectorRole: String?
    let processId: Int?
    let version: String?
    let decodesPermission: Bool
}

struct ResponseWireFormat: Equatable {
    let ok: Bool?
    let frontmost: Bool?
    let errorCodeIsAbsent: Bool
    let messageIsAbsent: Bool
}

struct ImmediateResponseResult: Equatable {
    let responseArrived: Bool
    let stdinKeptOpenAtReceipt: Bool
    let helperStillRunningAtReceipt: Bool
    let errorCode: String?
}

func commandWireFormat() throws -> CommandWireFormat {
    let command = AxCommand.setValue(
        bundleId: "com.example.target",
        processId: 42,
        version: "1.0",
        selector: AxSelector(role: "AXTextField", labels: ["Search"]),
        value: "private input"
    )
    let encoded = try JSONEncoder().encode(command)
    let object = try JSONSerialization.jsonObject(with: encoded) as? [String: Any]
    let payload = object?["setValue"] as? [String: Any]
    let decoded = try JSONDecoder().decode(AxCommand.self, from: Data("{\"permission\":{\"prompt\":true}}".utf8))

    return CommandWireFormat(
        bundleId: payload?["bundleId"] as? String,
        value: payload?["value"] as? String,
        selectorRole: (payload?["selector"] as? [String: Any])?["role"] as? String,
        processId: payload?["processId"] as? Int,
        version: payload?["version"] as? String,
        decodesPermission: decoded == .permission(prompt: true)
    )
}

struct NewCommandWireFormat: Equatable {
    let applicationInfoBundleId: String?
    let countProcessId: Int?
    let countMaxDepth: Int?
    let pressVersion: String?
}

func newCommandWireFormat() throws -> NewCommandWireFormat {
    let selector = AxSelector(role: "AXButton", labels: ["Add"])
    let info = try JSONSerialization.jsonObject(with: JSONEncoder().encode(AxCommand.applicationInfo(bundleId: "com.tencent.xinWeChat"))) as? [String: Any]
    let count = try JSONSerialization.jsonObject(with: JSONEncoder().encode(AxCommand.countMatches(bundleId: "com.tencent.xinWeChat", processId: 42, version: "4.1.10", selector: selector, maxDepth: 12))) as? [String: Any]
    let press = try JSONSerialization.jsonObject(with: JSONEncoder().encode(AxCommand.press(bundleId: "com.tencent.xinWeChat", processId: 42, version: "4.1.10", selector: selector))) as? [String: Any]
    return NewCommandWireFormat(
        applicationInfoBundleId: (info?["applicationInfo"] as? [String: Any])?["bundleId"] as? String,
        countProcessId: (count?["countMatches"] as? [String: Any])?["processId"] as? Int,
        countMaxDepth: (count?["countMatches"] as? [String: Any])?["maxDepth"] as? Int,
        pressVersion: (press?["press"] as? [String: Any])?["version"] as? String
    )
}

func responseWireFormat() throws -> ResponseWireFormat {
    let data = try JSONEncoder().encode(AxResponse.success(frontmost: true))
    let object = try JSONSerialization.jsonObject(with: data) as? [String: Any]

    return ResponseWireFormat(
        ok: object?["ok"] as? Bool,
        frontmost: object?["frontmost"] as? Bool,
        errorCodeIsAbsent: object?["errorCode"] == nil,
        messageIsAbsent: object?["message"] == nil
    )
}

func invalidRequestResponseArrivesBeforeInputCloses() throws -> ImmediateResponseResult {
    let packageDirectory = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
    let executable = packageDirectory.appendingPathComponent(".build/debug/macos-ax-helper")
    guard FileManager.default.isExecutableFile(atPath: executable.path) else {
        throw TestSupportError.helperUnavailable
    }

    let process = Process()
    let input = Pipe()
    let output = Pipe()
    let capture = LineCapture()
    process.executableURL = executable
    process.standardInput = input
    process.standardOutput = output
    try process.run()

    defer {
        output.fileHandleForReading.readabilityHandler = nil
        input.fileHandleForWriting.closeFile()
        if process.isRunning {
            process.terminate()
        }
        process.waitUntilExit()
    }

    output.fileHandleForReading.readabilityHandler = { handle in
        capture.append(handle.availableData)
    }
    input.fileHandleForWriting.write(Data("{}\n".utf8))

    guard let responseData = capture.waitForLine(until: Date().addingTimeInterval(0.75)) else {
        return ImmediateResponseResult(
            responseArrived: false,
            stdinKeptOpenAtReceipt: false,
            helperStillRunningAtReceipt: false,
            errorCode: nil
        )
    }

    let errorCode = (try? JSONSerialization.jsonObject(with: responseData)) as? [String: Any]
    return ImmediateResponseResult(
        responseArrived: true,
        stdinKeptOpenAtReceipt: true,
        helperStillRunningAtReceipt: process.isRunning,
        errorCode: errorCode?["errorCode"] as? String
    )
}

private enum TestSupportError: Error {
    case helperUnavailable
}

private final class LineCapture: @unchecked Sendable {
    private let condition = NSCondition()
    private var data = Data()

    func append(_ chunk: Data) {
        guard !chunk.isEmpty else { return }
        condition.lock()
        data.append(chunk)
        condition.broadcast()
        condition.unlock()
    }

    func waitForLine(until deadline: Date) -> Data? {
        condition.lock()
        defer { condition.unlock() }

        while !data.contains(0x0A) {
            guard condition.wait(until: deadline) else { return nil }
        }
        guard let newline = data.firstIndex(of: 0x0A) else { return nil }
        return data[..<newline]
    }
}
