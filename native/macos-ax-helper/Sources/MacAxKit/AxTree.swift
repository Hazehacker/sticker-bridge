import AppKit
import ApplicationServices
import Foundation

public enum AxFailure: Error, Sendable {
    case applicationNotRunning
    case notFrontmost
    case invalidRequest
    case attributeReadFailed(String)
    case selectorMissing
    case selectorAmbiguous(Int)
    case actionFailed(String)
}

public enum SelectorResolution: Equatable, Sendable {
    case missing
    case unique
    case ambiguous(Int)
}

public let maximumSafeDepth = 12

public func normalizedMaxDepth(_ value: Int) -> Int? {
    guard value >= 0 else { return nil }
    return min(value, maximumSafeDepth)
}

public func resolveMatchCount(_ count: Int) -> SelectorResolution {
    switch count {
    case 0:
        .missing
    case 1:
        .unique
    default:
        .ambiguous(count)
    }
}

public func resolveCompleteMatchCount(_ count: Int, traversalComplete: Bool) -> SelectorResolution? {
    traversalComplete ? resolveMatchCount(count) : nil
}

public func applicationElement(bundleId: String) throws -> AXUIElement {
    let applications = NSRunningApplication.runningApplications(withBundleIdentifier: bundleId)
    guard applications.count == 1, let application = applications.first else {
        throw AxFailure.applicationNotRunning
    }
    return AXUIElementCreateApplication(application.processIdentifier)
}

public struct ApplicationInfo: Equatable, Sendable { public let processId: Int32; public let version: String }
public func identityMatches(expectedProcessId: Int32, expectedVersion: String, actual: ApplicationInfo) -> Bool {
    expectedProcessId > 0 && !expectedVersion.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        && actual.processId == expectedProcessId && actual.version == expectedVersion
}
public func isValidCountQuery(selector: AxSelector, maxDepth: Int) -> Bool {
    selector.isValid && (0...maximumSafeDepth).contains(maxDepth)
}
public func applicationInfo(bundleId: String) throws -> ApplicationInfo {
    let apps = NSRunningApplication.runningApplications(withBundleIdentifier: bundleId)
    guard apps.count == 1, let app = apps.first,
          let bundle = app.bundleURL.flatMap(Bundle.init(url:)),
          let version = bundle.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String,
          !version.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw AxFailure.applicationNotRunning }
    return ApplicationInfo(processId: app.processIdentifier, version: version)
}
public func requireApplicationIdentity(bundleId: String, processId: Int32, version: String) throws {
    let actual = try applicationInfo(bundleId: bundleId)
    guard identityMatches(expectedProcessId: processId, expectedVersion: version, actual: actual) else { throw AxFailure.actionFailed("IdentityMismatch") }
}
public func strictMatchCount(bundleId: String, processId: Int32, version: String, selector: AxSelector, maxDepth: Int) throws -> Int {
    guard isValidCountQuery(selector: selector, maxDepth: maxDepth) else { throw AxFailure.invalidRequest }
    try requireApplicationIdentity(bundleId: bundleId, processId: processId, version: version)
    guard isFrontmost(bundleId: bundleId) else { throw AxFailure.notFrontmost }
    let matches = try findAllComplete(element: applicationElement(bundleId: bundleId), selector: selector, depth: 0, maxDepth: maxDepth)
    try requireApplicationIdentity(bundleId: bundleId, processId: processId, version: version)
    guard isFrontmost(bundleId: bundleId) else { throw AxFailure.notFrontmost }
    return matches.count
}

public func snapshot(element: AXUIElement, depth: Int, maxDepth: Int) -> AxNode {
    let role = readString(element, attribute: kAXRoleAttribute)
    let title = readString(element, attribute: kAXTitleAttribute)
    let description = readString(element, attribute: kAXDescriptionAttribute)
    let enabled = readBool(element, attribute: kAXEnabledAttribute)

    let limit = boundedSnapshotDepth(maxDepth)
    guard depth < limit else {
        return AxNode(role: role, title: title, description: description, enabled: enabled, children: [])
    }

    let children = readChildren(element).map { child in
        snapshot(element: child, depth: depth + 1, maxDepth: limit)
    }
    return AxNode(role: role, title: title, description: description, enabled: enabled, children: children)
}

public func boundedSnapshotDepth(_ value: Int) -> Int {
    min(max(value, 0), maximumSafeDepth)
}

public func findAll(root: AXUIElement, selector: AxSelector, maxDepth: Int) -> [AXUIElement] {
    guard selector.isValid, let limit = normalizedMaxDepth(maxDepth) else { return [] }
    return (try? findAllComplete(element: root, selector: selector, depth: 0, maxDepth: limit)) ?? []
}

func findUniqueComplete(root: AXUIElement, selector: AxSelector, maxDepth: Int) throws -> AXUIElement {
    guard selector.isValid, let limit = normalizedMaxDepth(maxDepth) else {
        throw AxFailure.invalidRequest
    }
    let matches = try findAllComplete(element: root, selector: selector, depth: 0, maxDepth: limit)
    switch resolveCompleteMatchCount(matches.count, traversalComplete: true) {
    case .some(.missing):
        throw AxFailure.selectorMissing
    case .some(.unique):
        return matches[0]
    case .some(.ambiguous(let count)):
        throw AxFailure.selectorAmbiguous(count)
    case .none:
        throw AxFailure.attributeReadFailed("TraversalIncomplete")
    }
}

func findAllComplete(element: AXUIElement, selector: AxSelector, depth: Int, maxDepth: Int) throws -> [AXUIElement] {
    let role = try readOptionalStringStrict(element, attribute: kAXRoleAttribute)
    let title = try readOptionalStringStrict(element, attribute: kAXTitleAttribute)
    let description = try readOptionalStringStrict(element, attribute: kAXDescriptionAttribute)
    var matches = selector.matches(role: role, title: title, description: description) ? [element] : []

    let children = try readChildrenStrict(element)
    guard depth < maxDepth else {
        guard children.isEmpty else { throw AxFailure.attributeReadFailed("TraversalIncomplete") }
        return matches
    }
    for child in children {
        matches.append(contentsOf: try findAllComplete(element: child, selector: selector, depth: depth + 1, maxDepth: maxDepth))
    }
    return matches
}

private func readString(_ element: AXUIElement, attribute: String) -> String? {
    readAttribute(element, attribute: attribute) as? String
}

private func readBool(_ element: AXUIElement, attribute: String) -> Bool? {
    readAttribute(element, attribute: attribute) as? Bool
}

private func readChildren(_ element: AXUIElement) -> [AXUIElement] {
    readAttribute(element, attribute: kAXChildrenAttribute) as? [AXUIElement] ?? []
}

private func readAttribute(_ element: AXUIElement, attribute: String) -> CFTypeRef? {
    var value: CFTypeRef?
    let result = AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
    return result == .success ? value : nil
}

private func readOptionalStringStrict(_ element: AXUIElement, attribute: String) throws -> String? {
    guard let value = try readOptionalAttributeStrict(element, attribute: attribute) else { return nil }
    guard let string = value as? String else { throw AxFailure.attributeReadFailed("UnexpectedAttributeType") }
    return string
}

private func readChildrenStrict(_ element: AXUIElement) throws -> [AXUIElement] {
    guard let value = try readOptionalAttributeStrict(element, attribute: kAXChildrenAttribute) else { return [] }
    guard let children = value as? [AXUIElement] else { throw AxFailure.attributeReadFailed("UnexpectedAttributeType") }
    return children
}

private func readOptionalAttributeStrict(_ element: AXUIElement, attribute: String) throws -> CFTypeRef? {
    var value: CFTypeRef?
    let result = AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
    switch result {
    case .success:
        guard let value else { throw AxFailure.attributeReadFailed("MissingAttributeValue") }
        return value
    case .noValue, .attributeUnsupported:
        return nil
    default:
        throw AxFailure.attributeReadFailed("AXRead:\(result.rawValue)")
    }
}
