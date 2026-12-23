// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MxrSwiftConformanceDrivers",
    platforms: [
        .macOS(.v14)
    ],
    dependencies: [
        .package(name: "MxrSDK", path: "../../../swift")
    ],
    targets: [
        .executableTarget(
            name: "MxrSwiftHTTPDriver",
            dependencies: [
                .product(name: "MxrCore", package: "MxrSDK"),
                .product(name: "MxrHTTP", package: "MxrSDK")
            ],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .executableTarget(
            name: "MxrSwiftIPCDriver",
            dependencies: [
                .product(name: "MxrCore", package: "MxrSDK"),
                .product(name: "MxrIPC", package: "MxrSDK")
            ],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        )
    ]
)
