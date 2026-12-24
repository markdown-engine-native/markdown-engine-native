// swift-tools-version: 5.9
//
// MarkdownEngineNative：Markdown 编辑 / 显示视图（macOS 用 AppKit，iOS / iPadOS 用 UIKit）和 Rust 核心的 Swift 包装。
// 先运行一次 scripts/build-xcframework.sh 编出 apple/CMarkdownEngineNative.xcframework（只有 macOS；要 iOS 加 --ios），
// 再按本地路径引用这个包。用法见 DEV.md「在 App 里使用」。

import PackageDescription

let package = Package(
    name: "MarkdownEngineNative",
    platforms: [.macOS(.v14), .iOS(.v17), .macCatalyst(.v17)],
    products: [
        .library(name: "MarkdownEngineNative", targets: ["MarkdownEngineNative"]),
    ],
    targets: [
        // Rust 核心（crates/mdcore）的静态库和 C 头文件 mdcore.h。
        .binaryTarget(name: "CMarkdownEngineNative", path: "apple/CMarkdownEngineNative.xcframework"),
        .target(
            name: "MarkdownEngineNative",
            dependencies: ["CMarkdownEngineNative"],
            path: "apple/Sources/MarkdownEngineNative",
            linkerSettings: [
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .macCatalyst])),
                .linkedFramework("CoreText"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreFoundation"),
            ]
        ),
    ]
)
