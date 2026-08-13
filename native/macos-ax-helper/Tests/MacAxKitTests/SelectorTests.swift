import Testing
@testable import MacAxKit

@Test func selectorRequiresRoleAndOneSemanticLabel() {
    let selector = AxSelector(role: "AXButton", labels: ["添加", "Add"])
    #expect(selector.matches(role: "AXButton", title: "添加", description: nil))
    #expect(selector.matches(role: "AXButton", title: nil, description: "Add"))
    #expect(!selector.matches(role: "AXTextField", title: "添加", description: nil))
    #expect(!selector.matches(role: "AXButton", title: "删除", description: nil))
}
