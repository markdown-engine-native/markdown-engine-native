#!/bin/bash
# 编译安卓版（在 Mac 上，不联网）：
#   1. Rust 核心 → android/markdown-engine/src/main/jniLibs/arm64-v8a/libmdcore.so（cargo-ndk，去掉调试信息）
#   2. Gradle 编出库和演示 App（android/demo/build/outputs/apk/debug/demo-debug.apk）
# --lib-only：只做第 1 步（引用这个库的 App 只要 .so，库的 Kotlin 代码由 App 自己的 Gradle 编）。
# 需要：安卓 SDK + NDK、rustup 的 aarch64-linux-android 目标、cargo-ndk；Gradle 用 android/gradlew（固定 9.8.0）
# 和本机已缓存的安卓 Gradle 插件 9.4.1（--offline，不联网）。
# 兼容 macOS 自带的 bash 3.2。
set -euo pipefail
LIB_ONLY=0
if [ "${1:-}" = "--lib-only" ]; then
  LIB_ONLY=1
fi
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  ANDROID_NDK_HOME="$(find "$SDK/ndk" -mindepth 1 -maxdepth 1 -type d | sort | tail -1)"
fi
export ANDROID_HOME="$SDK" ANDROID_NDK_HOME

cd "$ROOT"
LIBS="$ROOT/android/markdown-engine/src/main/jniLibs/arm64-v8a"
mkdir -p "$LIBS"
cargo ndk -t arm64-v8a rustc --offline --release -p markdown-engine-native --lib --crate-type cdylib
STRIP="$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -name llvm-strip | head -1)"
"$STRIP" --strip-debug -o "$LIBS/libmdcore.so" "$ROOT/target/aarch64-linux-android/release/libmdcore.so"

if [ "$LIB_ONLY" = 1 ]; then
  ls -la "$LIBS/libmdcore.so"
  exit 0
fi

cd "$ROOT/android"
printf 'sdk.dir=%s\n' "$SDK" > local.properties
./gradlew --offline --quiet :demo:assembleDebug
ls -la "$ROOT/android/demo/build/outputs/apk/debug/demo-debug.apk"
