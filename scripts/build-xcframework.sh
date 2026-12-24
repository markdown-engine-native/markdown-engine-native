#!/bin/bash
# 编出 apple/CMarkdownEngineNative.xcframework：静态库和 C 头文件，Package.swift 按本地路径引用它。
#   bash scripts/build-xcframework.sh          # 只有 macOS（arm64 + x86_64）
#   bash scripts/build-xcframework.sh --ios    # 再加 iOS 真机、模拟器、Mac Catalyst（都是 arm64）
# 离线编译（依赖用 ~/.cargo 的缓存，第一次先运行 scripts/fetch-deps.sh），源码没变时 cargo 不重编，
# 库和头文件没变时不重新打包。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT" || exit 1

IOS=0
case "${1:-}" in
  "") ;;
  --ios) IOS=1 ;;
  *) echo "未知参数：$1（只有 --ios）" >&2; exit 64 ;;
esac

MAC_TARGETS="aarch64-apple-darwin x86_64-apple-darwin"
# 每个目标是 xcframework 里的一个切片：真机、模拟器、Mac Catalyst（不接设备，在 Mac 上跑 UIKit 代码）。
IOS_TARGETS="aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-ios-macabi"
# 和 Package.swift 的最低版本一致。
export IPHONEOS_DEPLOYMENT_TARGET=17.0

TARGETS="$MAC_TARGETS"
if [ "$IOS" = 1 ]; then
  LIBDIR="$(rustc --print sysroot)/lib/rustlib"
  missing=""
  for t in $IOS_TARGETS; do
    [ -d "$LIBDIR/$t" ] || missing="$missing $t"
  done
  if [ -n "$missing" ]; then
    echo "还没装 iOS 的 Rust 编译目标，先运行：rustup target add$missing" >&2
    exit 1
  fi
  TARGETS="$TARGETS $IOS_TARGETS"
fi

args=()
for t in $TARGETS; do args+=(--target "$t"); done
cargo build --profile dist --offline -p markdown-engine-native --lib "${args[@]}" --quiet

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

inputs=("$WORK/libmdcore.a.new")
if [ "$IOS" = 1 ]; then
  for t in $IOS_TARGETS; do inputs+=("$ROOT/target/$t/dist/libmdcore.a"); done
fi
stamp="$(cat "${inputs[@]}" "$HDR/mdcore.h" "$HDR/module.modulemap" | shasum -a 256 | cut -d' ' -f1)"
if [ -d "$FW" ] && [ -f "$WORK/stamp" ] && [ "$(cat "$WORK/stamp")" = "$stamp" ]; then
  rm -f "$WORK/libmdcore.a.new"
  echo "没有改动：$FW"
  exit 0
fi
mv "$WORK/libmdcore.a.new" "$WORK/libmdcore.a"
slices=(-library "$WORK/libmdcore.a" -headers "$WORK/headers")
if [ "$IOS" = 1 ]; then
  for t in $IOS_TARGETS; do slices+=(-library "$ROOT/target/$t/dist/libmdcore.a" -headers "$WORK/headers"); done
fi
rm -rf "$FW"
xcodebuild -create-xcframework "${slices[@]}" -output "$FW" >/dev/null
echo "$stamp" > "$WORK/stamp"
echo "已生成：$FW"
