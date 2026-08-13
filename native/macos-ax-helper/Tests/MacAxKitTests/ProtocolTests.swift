import Testing
@testable import MacAxKit

@Test func commandUsesSwiftAssociatedValueCodableWireFormat() throws {
    let wireFormat = try commandWireFormat()

    #expect(wireFormat.bundleId == "com.example.target")
    #expect(wireFormat.value == "private input")
    #expect(wireFormat.selectorRole == "AXTextField")
    #expect(wireFormat.processId == 42)
    #expect(wireFormat.version == "1.0")
    #expect(wireFormat.decodesPermission)
}

@Test func newCommandsUseExactAssociatedValueWireFormat() throws {
    let wireFormat = try newCommandWireFormat()
    #expect(wireFormat.applicationInfoBundleId == "com.tencent.xinWeChat")
    #expect(wireFormat.countProcessId == 42)
    #expect(wireFormat.countMaxDepth == 12)
    #expect(wireFormat.pressVersion == "4.1.10")
}

@Test func identityAndCountQueryArgumentsFailClosed() {
    let actual = ApplicationInfo(processId: 42, version: "4.1.10")
    #expect(identityMatches(expectedProcessId: 42, expectedVersion: "4.1.10", actual: actual))
    #expect(!identityMatches(expectedProcessId: 43, expectedVersion: "4.1.10", actual: actual))
    #expect(!identityMatches(expectedProcessId: 42, expectedVersion: " ", actual: actual))
    #expect(isValidCountQuery(selector: AxSelector(role: "AXButton", labels: ["Add"]), maxDepth: 12))
    #expect(!isValidCountQuery(selector: AxSelector(role: "", labels: ["Add"]), maxDepth: 1))
    #expect(!isValidCountQuery(selector: AxSelector(role: "AXButton", labels: ["Add"]), maxDepth: 13))
}

@Test func responseEncodesOnlyDefinedFields() throws {
    let wireFormat = try responseWireFormat()

    #expect(wireFormat.ok == true)
    #expect(wireFormat.frontmost == true)
    #expect(wireFormat.errorCodeIsAbsent)
    #expect(wireFormat.messageIsAbsent)
}

@Test func errorMappingNeverEchoesSensitiveFailureText() {
    let response = failureResponse(for: .actionFailed("AXValue:-25204 secret-input /private/path"))

    #expect(response.errorCode == "ActionFailed")
    #expect(response.message == "Accessibility action failed (-25204).")
    #expect(!(response.message?.contains("secret-input") ?? true))
    #expect(!(response.message?.contains("/private/path") ?? true))
}

@Test func selectorResolutionFailsClosedUnlessExactlyOneMatch() {
    #expect(resolveMatchCount(0) == .missing)
    #expect(resolveMatchCount(1) == .unique)
    #expect(resolveMatchCount(2) == .ambiguous(2))
}

@Test func traversalDepthRejectsNegativeAndClampsExcessiveValues() {
    #expect(normalizedMaxDepth(-1) == nil)
    #expect(normalizedMaxDepth(4) == 4)
    #expect(normalizedMaxDepth(10_000) == maximumSafeDepth)
}

@Test func invalidSelectorsFailClosedBeforeAccessibilityTraversal() {
    let invalidSelectors = [
        AxSelector(role: "", labels: ["Add"]),
        AxSelector(role: "   ", labels: ["Add"]),
        AxSelector(role: "AXButton", labels: []),
        AxSelector(role: "AXButton", labels: [""]),
        AxSelector(role: "AXButton", labels: [" \n\t "]),
    ]

    for selector in invalidSelectors {
        #expect(!selector.isValid)
        #expect(!selector.matches(role: "AXButton", title: "Add", description: nil))
    }
    #expect(failureResponse(for: .invalidRequest).errorCode == "InvalidRequest")
}

@Test func incompleteTraversalCannotResolveAUniqueActionTarget() {
    #expect(resolveCompleteMatchCount(1, traversalComplete: false) == nil)
    #expect(resolveCompleteMatchCount(1, traversalComplete: true) == .unique)
}

@Test func invalidJsonReceivesAnImmediateResponseWhileInputRemainsOpen() throws {
    let response = try invalidRequestResponseArrivesBeforeInputCloses()

    #expect(response.responseArrived)
    #expect(response.stdinKeptOpenAtReceipt)
    #expect(response.helperStillRunningAtReceipt)
    #expect(response.errorCode == "InvalidRequest")
}
