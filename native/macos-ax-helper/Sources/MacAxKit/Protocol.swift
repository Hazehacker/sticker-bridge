import Foundation

public struct AxSelector: Codable, Sendable, Equatable {
    public let role: String
    public let labels: [String]

    public init(role: String, labels: [String]) {
        self.role = role
        self.labels = labels
    }

    public var isValid: Bool {
        !role.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !labels.isEmpty
            && labels.allSatisfy { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    public func matches(role: String?, title: String?, description: String?) -> Bool {
        guard isValid, role == self.role else { return false }
        let values = [title, description].compactMap { $0 }
        return labels.contains { label in values.contains(label) }
    }
}

public enum AxCommand: Codable, Sendable, Equatable {
    case permission(prompt: Bool)
    case frontmost(bundleId: String)
    case snapshot(bundleId: String, maxDepth: Int)
    case applicationInfo(bundleId: String)
    case countMatches(bundleId: String, processId: Int32, version: String, selector: AxSelector, maxDepth: Int)
    case activate(bundleId: String)
    case press(bundleId: String, processId: Int32, version: String, selector: AxSelector)
    case setValue(bundleId: String, processId: Int32, version: String, selector: AxSelector, value: String)
}

public struct AxNode: Codable, Sendable, Equatable {
    public let role: String?
    public let title: String?
    public let description: String?
    public let enabled: Bool?
    public let children: [AxNode]

    public init(
        role: String?,
        title: String?,
        description: String?,
        enabled: Bool?,
        children: [AxNode]
    ) {
        self.role = role
        self.title = title
        self.description = description
        self.enabled = enabled
        self.children = children
    }
}

public struct AxResponse: Codable, Sendable, Equatable {
    public let ok: Bool
    public let errorCode: String?
    public let message: String?
    public let trusted: Bool?
    public let frontmost: Bool?
    public let tree: AxNode?
    public let processId: Int32?
    public let version: String?
    public let matchCount: Int?

    public init(
        ok: Bool,
        errorCode: String? = nil,
        message: String? = nil,
        trusted: Bool? = nil,
        frontmost: Bool? = nil,
        tree: AxNode? = nil, processId: Int32? = nil, version: String? = nil, matchCount: Int? = nil
    ) {
        self.ok = ok
        self.errorCode = errorCode
        self.message = message
        self.trusted = trusted
        self.frontmost = frontmost
        self.tree = tree
        self.processId = processId
        self.version = version
        self.matchCount = matchCount
    }

    public static func success(trusted: Bool? = nil, frontmost: Bool? = nil, tree: AxNode? = nil, processId: Int32? = nil, version: String? = nil, matchCount: Int? = nil) -> Self {
        Self(ok: true, trusted: trusted, frontmost: frontmost, tree: tree, processId: processId, version: version, matchCount: matchCount)
    }
}

public func invalidRequestResponse() -> AxResponse {
    AxResponse(ok: false, errorCode: "InvalidRequest", message: "Request could not be processed.")
}

public func failureResponse(for failure: AxFailure) -> AxResponse {
    switch failure {
    case .applicationNotRunning:
        return AxResponse(ok: false, errorCode: "ApplicationNotRunning", message: "Target application is not running.")
    case .notFrontmost:
        return AxResponse(ok: false, errorCode: "NotFrontmost", message: "Target application is not frontmost.")
    case .invalidRequest:
        return invalidRequestResponse()
    case .attributeReadFailed:
        return AxResponse(ok: false, errorCode: "ActionFailed", message: "Accessibility action failed.")
    case .selectorMissing:
        return AxResponse(ok: false, errorCode: "SelectorMissing", message: "No matching accessibility element was found.")
    case .selectorAmbiguous:
        return AxResponse(ok: false, errorCode: "SelectorAmbiguous", message: "Accessibility selector is ambiguous.")
    case .actionFailed(let detail):
        let message = axErrorNumber(in: detail).map { "Accessibility action failed (\($0))." }
            ?? "Accessibility action failed."
        return AxResponse(ok: false, errorCode: "ActionFailed", message: message)
    }
}

public func permissionDeniedResponse() -> AxResponse {
    AxResponse(ok: false, errorCode: "PermissionDenied", message: "Accessibility permission is required.")
}

private func axErrorNumber(in detail: String) -> Int? {
    guard let separator = detail.lastIndex(of: ":") else { return nil }
    let suffix = detail[detail.index(after: separator)...]
    let number = suffix.prefix { $0.isNumber || $0 == "-" }
    return Int(number)
}
