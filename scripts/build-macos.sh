#!/bin/bash
# 在 Mac 上离线编译：Rust 核心（静态库 + mdbench）、跑单元测试、生成并编译 macOS 演示 App。
# 先运行过一次 scripts/fetch-deps.sh。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

cd "$ROOT"
cargo test --offline -p markdown-engine-native --lib
cargo build --release --offline -p markdown-engine-native --target aarch64-apple-darwin

# The Swift package needs the XCFramework before Xcode resolves it.
bash "$ROOT/scripts/build-xcframework.sh"

cd "$ROOT/demo/macos"
xcodegen generate --quiet
xcodebuild -project MdDemo.xcodeproj -scheme MdDemo -configuration Debug \
  -derivedDataPath build -quiet build

echo "App: $ROOT/demo/macos/build/Build/Products/Debug/MdDemo.app"
echo "计时: $ROOT/target/aarch64-apple-darwin/release/mdbench $ROOT/samples/demo.md 720 20"
