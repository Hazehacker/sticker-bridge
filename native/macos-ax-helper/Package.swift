// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "macos-ax-helper",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "MacAxKit", targets: ["MacAxKit"]),
        .executable(name: "macos-ax-helper", targets: ["MacAxHelper"]),
    ],
    targets: [
        .target(name: "MacAxKit"),
        .executableTarget(name: "MacAxHelper", dependencies: ["MacAxKit"]),
        .testTarget(name: "MacAxKitTests", dependencies: ["MacAxKit"]),
    ]
)
