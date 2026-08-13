import Foundation
@testable import MacAxKit

struct CommandWireFormat: Equatable {
    let bundleId: String?
    let value: String?
    let selectorRole: String?
    let decodesPermission: Bool
}

struct ResponseWireFormat: Equatable {
    let ok: Bool?
    let frontmost: Bool?
    let errorCodeIsAbsent: Bool
    let messageIsAbsent: Bool
}

func commandWireFormat() throws -> CommandWireFormat {
    let command = AxCommand.setValue(
        bundleId: "com.example.target",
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
        decodesPermission: decoded == .permission(prompt: true)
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
