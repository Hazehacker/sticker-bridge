import AppKit
import ApplicationServices
import Foundation

public enum AxFailure: Error, Sendable {
    case applicationNotRunning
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

public func applicationElement(bundleId: String) throws -> AXUIElement {
    let applications = NSRunningApplication.runningApplications(withBundleIdentifier: bundleId)
    guard applications.count == 1, let application = applications.first else {
        throw AxFailure.applicationNotRunning
    }
    return AXUIElementCreateApplication(application.processIdentifier)
}

public func snapshot(element: AXUIElement, depth: Int, maxDepth: Int) -> AxNode {
    let role = readString(element, attribute: kAXRoleAttribute)
    let title = readString(element, attribute: kAXTitleAttribute)
    let description = readString(element, attribute: kAXDescriptionAttribute)
    let enabled = readBool(element, attribute: kAXEnabledAttribute)

    guard let limit = normalizedMaxDepth(maxDepth), depth < limit else {
        return AxNode(role: role, title: title, description: description, enabled: enabled, children: [])
    }

    let children = readChildren(element).map { child in
        snapshot(element: child, depth: depth + 1, maxDepth: limit)
    }
    return AxNode(role: role, title: title, description: description, enabled: enabled, children: children)
}

public func findAll(root: AXUIElement, selector: AxSelector, maxDepth: Int) -> [AXUIElement] {
    guard let limit = normalizedMaxDepth(maxDepth) else { return [] }
    return findAll(element: root, selector: selector, depth: 0, maxDepth: limit)
}

private func findAll(element: AXUIElement, selector: AxSelector, depth: Int, maxDepth: Int) -> [AXUIElement] {
    let role = readString(element, attribute: kAXRoleAttribute)
    let title = readString(element, attribute: kAXTitleAttribute)
    let description = readString(element, attribute: kAXDescriptionAttribute)
    var matches = selector.matches(role: role, title: title, description: description) ? [element] : []

    guard depth < maxDepth else { return matches }
    for child in readChildren(element) {
        matches.append(contentsOf: findAll(element: child, selector: selector, depth: depth + 1, maxDepth: maxDepth))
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
