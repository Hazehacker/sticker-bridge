import Testing
@testable import MacAxKit

@Test func commandUsesSwiftAssociatedValueCodableWireFormat() throws {
    let wireFormat = try commandWireFormat()

    #expect(wireFormat.bundleId == "com.example.target")
    #expect(wireFormat.value == "private input")
    #expect(wireFormat.selectorRole == "AXTextField")
    #expect(wireFormat.decodesPermission)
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
