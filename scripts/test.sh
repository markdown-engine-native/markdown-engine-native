#!/bin/bash
# 跑全部测试（在 Mac 上）：
#   1. 引擎：单元测试 + tests/editing/*.cases 编辑场景（每一步都检查光标、撤销重做、重新排版一致等）
#   2. macOS：编出演示 App，用合成的真实按键事件把同一批场景再跑一遍（按键 → 输入法 / 按键绑定 → 引擎）
#   3. 网页：装了 Google Chrome 时，同一批场景在浏览器里再跑一遍（scripts/test-web.sh）
# 离线编译，先运行过一次 scripts/fetch-deps.sh。兼容 macOS 自带的 bash 3.2。
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
USER="$(id -un)"
LOGNAME="$USER"
export USER LOGNAME
failed=0

cd "$ROOT" || exit 1
echo "== 引擎：单元测试"
if ! cargo test --offline -p markdown-engine-native --lib --quiet 2>&1 | grep -E "test result|panicked|^error|FAILED"; then :; fi
cargo test --offline -p markdown-engine-native --lib --quiet >/dev/null 2>&1 || failed=1

echo "== 引擎：编辑场景"
out="$(cargo test --offline -p markdown-engine-native --test editing -- --nocapture 2>&1)" || failed=1
printf '%s\n' "$out" | grep -E "^(✗|  - |    want|    got)|^editing scenarios" | awk '!seen[$0]++'

echo "== 引擎：随机文本和真实文档（不许出错退出）"
out="$(cargo test --offline --release -p markdown-engine-native --test robustness --test corpus --test ime_fuzz -- --nocapture 2>&1)" || failed=1
printf '%s\n' "$out" | grep -E "texts,|inputs panicked|  text |rounds failed|^panic: |^marked lost" | awk '!seen[$0]++'

echo "== macOS：真实按键路径"
bash "$ROOT/scripts/build-xcframework.sh" >/dev/null || exit 1
cd "$ROOT/demo/macos" || exit 1
xcodegen generate --quiet || exit 1
xcodebuild -project MdDemo.xcodeproj -scheme MdDemo -configuration Debug -destination 'platform=macOS' \
  -derivedDataPath build -quiet build 2>&1 | grep -E "error|warning: " || true
app="$ROOT/demo/macos/build/Build/Products/Debug/MdDemo.app/Contents/MacOS/MdDemo"
out="$("$app" --cases "$ROOT/tests/editing")" || failed=1
printf '%s\n' "$out" | grep -Ev "^✓"

echo "== Swift 包的宿主接口"
out="$("$app" --api-test)" || failed=1
printf '%s\n' "$out" | grep -Ev "^✓"

if [ -x "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" ] && command -v node >/dev/null 2>&1; then
  echo "== 网页：浏览器里的接口检查和真实按键路径"
  out="$(bash "$ROOT/scripts/test-web.sh" --suites units,api,cases 2>&1)" || failed=1
  printf '%s\n' "$out" | grep -Ev "^(✓|wasm:)"
  echo "== 网页：完整版 wasm（带泰文等的分词词典）的接口检查"
  out="$(node "$ROOT/web/test/run.mjs" --wasm full --suites units,api 2>&1)" || failed=1
  printf '%s\n' "$out" | grep -Ev "^(✓|wasm:)"
fi

if [ "$failed" -ne 0 ]; then
  echo "有测试失败"
  exit 1
fi
echo "全部通过"
