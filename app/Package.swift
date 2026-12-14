// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "nnShaper",
    platforms: [
        .macOS(.v13)
    ],
    products: [
        .executable(name: "nnShaper", targets: ["nnShaper"])
    ],
    targets: [
        .executableTarget(
            name: "nnShaper",
            path: "Sources/nnShaper"
        )
    ]
)
