// swift-tools-version:5.7
// WirePack for Swift (iOS, macOS). Produces the same bytes as the Rust implementation.
import PackageDescription

let package = Package(
    name: "WirePack",
    platforms: [.iOS(.v13), .macOS(.v10_15)],
    products: [.library(name: "WirePack", targets: ["WirePack"])],
    targets: [
        .target(name: "WirePack"),
        .testTarget(name: "WirePackTests", dependencies: ["WirePack"]),
    ]
)
