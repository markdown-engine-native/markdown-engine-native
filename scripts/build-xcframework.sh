#!/bin/bash
# 编出 apple/CMarkdownEngineNative.xcframework：arm64 + x86_64 的 macOS 静态库和 C 头文件，
# Package.swift 按本地路径引用它。离线编译（依赖用 ~/.cargo 的缓存，第一次先运行 scripts/fetch-deps.sh），
# 源码没变时 cargo 不重编，库和头文件没变时不重新打包。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT" || exit 1

for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --profile dist --offline -p markdown-engine-native --lib --target "$t" --quiet
done

FW="$ROOT/apple/CMarkdownEngineNative.xcframework"
WORK="$ROOT/target/xcframework"
HDR="$WORK/headers/CMarkdownEngineNative"
mkdir -p "$HDR"
lipo -create \
  "$ROOT/target/aarch64-apple-darwin/dist/libmdcore.a" \
  "$ROOT/target/x86_64-apple-darwin/dist/libmdcore.a" \
  -output "$WORK/libmdcore.a.new"
cp "$ROOT/crates/mdcore/include/mdcore.h" "$HDR/mdcore.h"
# 头文件放在和模块同名的子目录里：多个 xcframework 的 module.modulemap 不会在 include 目录里互相覆盖。
cat > "$HDR/module.modulemap" <<'MAP'
module CMarkdownEngineNative {
    header "mdcore.h"
    export *
}
MAP

stamp="$(cat "$WORK/libmdcore.a.new" "$HDR/mdcore.h" "$HDR/module.modulemap" | shasum -a 256 | cut -d' ' -f1)"
if [ -d "$FW" ] && [ -f "$WORK/stamp" ] && [ "$(cat "$WORK/stamp")" = "$stamp" ]; then
  rm -f "$WORK/libmdcore.a.new"
  echo "没有改动：$FW"
  exit 0
fi
mv "$WORK/libmdcore.a.new" "$WORK/libmdcore.a"
rm -rf "$FW"
xcodebuild -create-xcframework -library "$WORK/libmdcore.a" -headers "$WORK/headers" -output "$FW" >/dev/null
echo "$stamp" > "$WORK/stamp"
echo "已生成：$FW"
