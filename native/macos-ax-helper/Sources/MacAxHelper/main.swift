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
        guard let depth = normalizedMaxDepth(maxDepth) else { return invalidRequestResponse() }
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        return .success(tree: snapshot(element: try applicationElement(bundleId: bundleId), depth: 0, maxDepth: depth))
    case .activate(let bundleId):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        try activate(bundleId: bundleId)
        return .success()
    case .press(let bundleId, let selector):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        try press(bundleId: bundleId, selector: selector)
        return .success()
    case .setValue(let bundleId, let selector, let value):
        guard accessibilityTrusted(prompt: false) else { return permissionDeniedResponse() }
        try setValue(bundleId: bundleId, selector: selector, value: value)
        return .success()
    }
}

private func write(_ response: AxResponse) {
    guard let data = try? encoder.encode(response), let line = String(data: data, encoding: .utf8) else {
        return
    }
    print(line)
}
