import AppKit
import ApplicationServices
import Foundation

public func accessibilityTrusted(prompt: Bool) -> Bool {
    // The CF constant is imported as mutable global state in Swift 6. Use its documented key
    // directly so this synchronous permission query remains concurrency-safe.
    let options = ["AXTrustedCheckOptionPrompt": prompt] as CFDictionary
    return AXIsProcessTrustedWithOptions(options)
}

public func isFrontmost(bundleId: String) -> Bool {
    NSWorkspace.shared.frontmostApplication?.bundleIdentifier == bundleId
}

public func activate(bundleId: String) throws {
    let applications = NSRunningApplication.runningApplications(withBundleIdentifier: bundleId)
    guard applications.count == 1, let application = applications.first else {
        throw AxFailure.applicationNotRunning
    }
    application.activate(options: [.activateAllWindows])
}

public func press(bundleId: String, selector: AxSelector) throws {
    let matches = findAll(root: try applicationElement(bundleId: bundleId), selector: selector, maxDepth: maximumSafeDepth)
    try requireUniqueMatch(matches.count)
    let result = AXUIElementPerformAction(matches[0], kAXPressAction as CFString)
    guard result == .success else { throw AxFailure.actionFailed("AXPress:\(result.rawValue)") }
}

public func setValue(bundleId: String, selector: AxSelector, value: String) throws {
    let matches = findAll(root: try applicationElement(bundleId: bundleId), selector: selector, maxDepth: maximumSafeDepth)
    try requireUniqueMatch(matches.count)
    let result = AXUIElementSetAttributeValue(matches[0], kAXValueAttribute as CFString, value as CFString)
    guard result == .success else { throw AxFailure.actionFailed("AXValue:\(result.rawValue)") }
}

private func requireUniqueMatch(_ count: Int) throws {
    switch resolveMatchCount(count) {
    case .missing:
        throw AxFailure.selectorMissing
    case .unique:
        return
    case .ambiguous(let count):
        throw AxFailure.selectorAmbiguous(count)
    }
}
