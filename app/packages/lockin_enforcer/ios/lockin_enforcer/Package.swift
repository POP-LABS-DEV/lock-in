// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "lockin_enforcer",
    platforms: [
        .iOS("16.0")
    ],
    products: [
        .library(name: "lockin-enforcer", targets: ["lockin_enforcer"])
    ],
    dependencies: [
        .package(name: "FlutterFramework", path: "../FlutterFramework")
    ],
    targets: [
        .target(
            name: "lockin_enforcer",
            dependencies: [
                .product(name: "FlutterFramework", package: "FlutterFramework")
            ],
            linkerSettings: [
                .linkedFramework("FamilyControls"),
                .linkedFramework("ManagedSettings"),
                .linkedFramework("DeviceActivity"),
                .linkedFramework("NetworkExtension"),
                .linkedFramework("SafariServices"),
                .linkedFramework("CoreLocation"),
                .linkedFramework("CoreBluetooth"),
                .linkedFramework("EventKit"),
                .linkedFramework("PhotosUI"),
                .linkedFramework("UserNotifications"),
                .linkedFramework("BackgroundTasks"),
                .linkedLibrary("lockin_ffi"),
                .linkedLibrary("c++"),
            ]
        )
    ]
)
