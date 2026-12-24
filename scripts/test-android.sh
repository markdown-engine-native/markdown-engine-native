#!/bin/bash
# 安卓自动化测试（在 Mac 上）：
#   1. 用专用的模拟器 mdengine_test（安卓 16，arm64）：没开就在后台无窗口启动，等它开机。接着的真机和别人开的
#      模拟器都不碰；要在某台设备上跑，自己写明 ANDROID_SERIAL=序列号（动真机前先问用户）
#   2. 编译并安装演示 App（scripts/build-android.sh）
#   3. 引擎自己的测试在设备上跑（单元测试、编辑场景、随机文本、样张回放；用安卓的系统字体排版）
#   4. 在 App 里用真实的按键事件和输入法接口跑 tests/editing/*.cases（和 macOS 的 MdDemo --cases 同一批场景）
#   5. 用合成的触摸检查点按、把手、长按、横扫宽表格、输入法组字和宿主接口
#   6. 截一张示例文档的图：demo/macos/build/android-snapshot.png
# 用法：bash scripts/test-android.sh [--no-build]。兼容 macOS 自带的 bash 3.2。
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
ADB="$SDK/platform-tools/adb"
PKG=tech.xvanturing.markdownengine.demo
AVD=mdengine_test
OUT="$ROOT/demo/macos/build"
mkdir -p "$OUT"
failed=0

if [ -z "${ANDROID_SERIAL:-}" ]; then
  # The emulator that runs our AVD, whatever port it got.
  used=" "
  for s in $("$ADB" devices | awk '/^emulator-/ { print $1 }'); do
    used="$used$s "
    if [ "$("$ADB" -s "$s" emu avd name 2>/dev/null | head -1 | tr -d '\r')" = "$AVD" ]; then ANDROID_SERIAL="$s"; fi
  done
  if [ -z "${ANDROID_SERIAL:-}" ]; then
    port=5554
    while case "$used" in *" emulator-$port "*) true ;; *) false ;; esac; do port=$((port + 2)); done
    ANDROID_SERIAL="emulator-$port"
  fi
fi
export ANDROID_SERIAL
if ! "$ADB" get-state >/dev/null 2>&1; then
  case "$ANDROID_SERIAL" in emulator-*) ;; *) echo "没有接着设备 $ANDROID_SERIAL"; exit 1 ;; esac
  echo "== 启动模拟器 ${AVD}（${ANDROID_SERIAL}）"
  nohup "$SDK/emulator/emulator" -avd "$AVD" -port "${ANDROID_SERIAL#emulator-}" -no-window -no-audio -no-boot-anim -no-snapshot-save \
    -gpu swiftshader_indirect >/tmp/mdengine-emulator.log 2>&1 &
  "$ADB" wait-for-device
fi
n=0
until [ "$("$ADB" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ]; do
  n=$((n + 1))
  if [ "$n" -gt 180 ]; then echo "模拟器 3 分钟内没有开机"; exit 1; fi
  sleep 1
done

if [ "${1:-}" != "--no-build" ]; then
  echo "== 编译"
  bash "$ROOT/scripts/build-android.sh" >/dev/null || exit 1
fi
echo "== 安装"
"$ADB" install -r -t "$ROOT/android/demo/build/outputs/apk/debug/demo-debug.apk" >/dev/null || exit 1

# Starts the demo in a test mode (extra arguments go to `am start`) and waits for files/done.
run_mode() {
  # The screen on (a device left alone sleeps; the test then runs behind the lock screen).
  "$ADB" shell input keyevent KEYCODE_WAKEUP
  "$ADB" shell am force-stop "$PKG"
  "$ADB" shell run-as "$PKG" rm -f files/done
  "$ADB" shell am start -n "$PKG/.MainActivity" "$@" >/dev/null
  local i=0
  until "$ADB" shell run-as "$PKG" ls files/done >/dev/null 2>&1; do
    i=$((i + 1))
    if [ "$i" -gt 300 ]; then echo "超时：$*"; return 1; fi
    sleep 0.5
  done
}

echo "== 引擎：在设备上跑测试"
export PATH="$HOME/.cargo/bin:$PATH"
NDK="${ANDROID_NDK_HOME:-$(find "$SDK/ndk" -mindepth 1 -maxdepth 1 -type d | sort | tail -1)}"
export ANDROID_NDK_HOME="$NDK"
STRIP="$(find "$NDK/toolchains/llvm/prebuilt" -name llvm-strip | head -1)"
(cd "$ROOT" && cargo ndk -t arm64-v8a test --offline --release -p markdown-engine-native --no-run >/dev/null 2>&1) || { echo "测试程序编译失败"; exit 1; }
DEPS="$ROOT/target/aarch64-linux-android/release/deps"
TMP="$(mktemp -d)"
for t in mdcore editing robustness corpus; do
  # The newest test executable of that name (deps/<name>-<hash>).
  f=""
  for c in "$DEPS/$t"-*; do
    case "$c" in *.*) continue ;; esac
    [ -x "$c" ] || continue
    if [ -z "$f" ] || [ "$c" -nt "$f" ]; then f="$c"; fi
  done
  "$STRIP" --strip-debug -o "$TMP/$t" "$f"
done
DEV=/data/local/tmp/mdtest
"$ADB" shell rm -rf "$DEV"
"$ADB" shell mkdir -p "$DEV/root/tests"
"$ADB" push "$TMP/." "$DEV/bin" >/dev/null 2>&1
"$ADB" push "$ROOT/tests/editing" "$DEV/root/tests/" >/dev/null 2>&1
"$ADB" push "$ROOT/samples" "$ROOT/docs" "$ROOT/README.md" "$ROOT/DEV.md" "$DEV/root/" >/dev/null 2>&1
rm -rf "$TMP"
for t in mdcore editing robustness corpus; do
  out="$("$ADB" shell "cd $DEV && chmod +x bin/$t && MD_ROOT=$DEV/root ./bin/$t --nocapture 2>&1; echo exit=\$?")"
  printf '%s\n' "$out" | grep -E "^test result|scenarios:|texts,|^✗|^  - |panicked" | grep -v ICU4X | awk '!seen[$0]++'
  printf '%s\n' "$out" | grep -q "^exit=0" || failed=1
done

echo "== 安卓：真实按键路径"
if run_mode --es mode cases; then
  report="$("$ADB" shell run-as "$PKG" cat files/cases.txt)"
  printf '%s\n' "$report" | grep -Ev "^✓"
  printf '%s\n' "$report" | grep -q " 0 failed" || failed=1
else
  failed=1
fi

echo "== 安卓：触摸和宿主接口"
if run_mode --es mode apitest; then
  report="$("$ADB" shell run-as "$PKG" cat files/apitest.txt)"
  printf '%s\n' "$report" | grep -Ev "^✓"
  printf '%s\n' "$report" | grep -q "all passed" || failed=1
else
  failed=1
fi

echo "== 截图"
if run_mode --es mode snapshot --es file demo.md; then
  "$ADB" exec-out run-as "$PKG" cat files/snapshot.png >"$OUT/android-snapshot.png"
  echo "$OUT/android-snapshot.png"
else
  failed=1
fi

if [ "$failed" -ne 0 ]; then
  echo "有测试失败"
  exit 1
fi
echo "全部通过"
