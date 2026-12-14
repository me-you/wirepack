// swift-tools-version:5.7
// Swift Package Manager entry for the repository root, so the Swift implementation can be added
// by repository URL. The sources live in wirepack-swift/.
import PackageDescription

let package = Package(
    name: "WirePack",
    platforms: [.iOS(.v13), .macOS(.v10_15)],
    products: [.library(name: "WirePack", targets: ["WirePack"])],
    targets: [
        .target(name: "WirePack", path: "wirepack-swift/Sources/WirePack"),
        .testTarget(name: "WirePackTests", dependencies: ["WirePack"], path: "wirepack-swift/Tests/WirePackTests"),
    ]
)
