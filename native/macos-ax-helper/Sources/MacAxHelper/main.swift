import MacAxKit
import Foundation

let decoder = JSONDecoder()
let encoder = JSONEncoder()

while let line = readLine(strippingNewline: true) {
    let response: AxResponse
    guard let data = line.data(using: .utf8), let command = try? decoder.decode(AxCommand.self, from: data) else {
        response = invalidRequestResponse()
        write(response)
        continue
    }

    do {
        response = try execute(command)
    } catch let failure as AxFailure {
        response = failureResponse(for: failure)
    } catch {
        response = invalidRequestResponse()
    }
    write(response)
}

private func execute(_ command: AxCommand) throws -> AxResponse {
    switch command {
    case .permission(let prompt):
        let trusted = accessibilityTrusted(prompt: prompt)
        return trusted ? .success(trusted: true) : permissionDeniedResponse()
    case .frontmost(let bundleId):
        return .success(frontmost: isFrontmost(bundleId: bundleId))
    case .snapshot(let bundleId, let maxDepth):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        return .success(tree: snapshot(element: try applicationElement(bundleId: bundleId), depth: 0, maxDepth: boundedSnapshotDepth(maxDepth)))
    case .applicationInfo(let bundleId):
        let info = try applicationInfo(bundleId: bundleId)
        return .success(processId: info.processId, version: info.version)
    case .countMatches(let bundleId, let processId, let version, let selector, let maxDepth):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        return .success(matchCount: try strictMatchCount(bundleId: bundleId, processId: processId, version: version, selector: selector, maxDepth: maxDepth))
    case .activate(let bundleId):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        try activate(bundleId: bundleId)
        return .success()
    case .press(let bundleId, let processId, let version, let selector):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        try press(bundleId: bundleId, processId: processId, version: version, selector: selector)
        return .success()
    case .setValue(let bundleId, let processId, let version, let selector, let value):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        try setValue(bundleId: bundleId, processId: processId, version: version, selector: selector, value: value)
        return .success()
    }
}

private func write(_ response: AxResponse) {
    guard let data = try? encoder.encode(response) else {
        return
    }
    FileHandle.standardOutput.write(data)
    FileHandle.standardOutput.write(Data([0x0A]))
}
