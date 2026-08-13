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
    guard application.activate(options: [.activateAllWindows]) else {
        throw AxFailure.actionFailed("AXActivate:0")
    }
}

public func press(bundleId: String, processId: Int32, version: String, selector: AxSelector) throws {
    guard selector.isValid else { throw AxFailure.invalidRequest }
    guard isFrontmost(bundleId: bundleId) else { throw AxFailure.notFrontmost }
    try requireApplicationIdentity(bundleId: bundleId, processId: processId, version: version)
    let element = try findUniqueComplete(root: applicationElement(bundleId: bundleId), selector: selector, maxDepth: maximumSafeDepth)
    guard isFrontmost(bundleId: bundleId) else { throw AxFailure.notFrontmost }
    try requireApplicationIdentity(bundleId: bundleId, processId: processId, version: version)
    let result = AXUIElementPerformAction(element, kAXPressAction as CFString)
    guard result == .success else { throw AxFailure.actionFailed("AXPress:\(result.rawValue)") }
}

public func setValue(bundleId: String, processId: Int32, version: String, selector: AxSelector, value: String) throws {
    guard selector.isValid else { throw AxFailure.invalidRequest }
    guard isFrontmost(bundleId: bundleId) else { throw AxFailure.notFrontmost }
    try requireApplicationIdentity(bundleId: bundleId, processId: processId, version: version)
    let element = try findUniqueComplete(root: applicationElement(bundleId: bundleId), selector: selector, maxDepth: maximumSafeDepth)
    guard isFrontmost(bundleId: bundleId) else { throw AxFailure.notFrontmost }
    try requireApplicationIdentity(bundleId: bundleId, processId: processId, version: version)
    let result = AXUIElementSetAttributeValue(element, kAXValueAttribute as CFString, value as CFString)
    guard result == .success else { throw AxFailure.actionFailed("AXValue:\(result.rawValue)") }
}
