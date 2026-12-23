// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MxrSDK",
    platforms: [
        .iOS(.v17),
        .macOS(.v14)
    ],
    products: [
        .library(
            name: "MxrCore",
            targets: ["MxrCore"]
        ),
        .library(
            name: "MxrHTTP",
            targets: ["MxrHTTP"]
        ),
        .library(
            name: "MxrIPC",
            targets: ["MxrIPC"]
        ),
        .executable(
            name: "MxrIPCExample",
            targets: ["MxrIPCExample"]
        )
    ],
    targets: [
        .target(
            name: "MxrCore",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .target(
            name: "MxrHTTP",
            dependencies: ["MxrCore"],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .target(
            name: "MxrIPC",
            dependencies: ["MxrCore"],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .executableTarget(
            name: "MxrIPCExample",
            dependencies: ["MxrCore", "MxrIPC"],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .testTarget(
            name: "MxrCoreTests",
            dependencies: ["MxrCore"],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .testTarget(
            name: "MxrHTTPTests",
            dependencies: ["MxrCore", "MxrHTTP"],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .testTarget(
            name: "MxrIPCTests",
            dependencies: ["MxrCore", "MxrIPC", "MxrHTTP"],
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        )
    ]
)
