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
