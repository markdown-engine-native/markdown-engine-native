#!/bin/bash
# iOS / iPadOS 版的测试，在 Mac 上跑，不需要设备和模拟器（要先装 iOS 的 Rust 编译目标，见 build-xcframework.sh --ios）：
#   1. 编 iOS 切片，检查真机和模拟器版的演示 App 编得过、链接得上
#   2. 把同一份 UIKit 代码编成 Mac Catalyst 版，在后台跑它的自测（demo/ios/Sources/SelfTest.swift）
# 报告和截图在 demo/ios/build/selftest/。证明不了的：触摸手感、系统选字手柄、iPhone 上的字体（要在真机上看）。
# 用法：bash scripts/test-ios.sh              两步都跑
#       bash scripts/test-ios.sh --quick      只跑第 2 步
#       bash scripts/test-ios.sh --device     装到接着的那一台 iPhone / iPad 上，跑同一份自测，报告和截图拷回来（动设备前先问用户）
#       bash scripts/test-ios.sh --touch      在接着的 iPhone / iPad 上用真实触摸和系统键盘测（demo/ios/UITests，手机要解锁，
#                                             测试期间不能用；第一次可能要在手机的「设置 › 开发者」里打开「启用 UI 自动化」）
#       bash scripts/test-ios.sh --register   同 --device，另外允许 Xcode 在开发者账号里登记 App ID、设备和描述文件（第一次用）
# 兼容 macOS 自带的 bash 3.2。
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
USER="$(id -un)"
LOGNAME="$USER"
export USER LOGNAME
failed=0
bash "$ROOT/scripts/build-xcframework.sh" --ios || exit 1
cd "$ROOT/demo/ios" || exit 1
xcodegen generate --quiet || exit 1
B="$ROOT/demo/ios/build"
mkdir -p "$B"

# build <name> <destination> [settings…]: each with its own build folder, so they can run side by side.
build() {
  local name="$1" dest="$2"
  shift 2
  if ! xcodebuild -project MdDemoIOS.xcodeproj -scheme MdDemoIOS -configuration Debug -destination "$dest" \
      -derivedDataPath "$B/$name" "$@" build >"$B/$name.log" 2>&1; then
    echo "$name 编译失败（全文 $B/$name.log）："
    grep -E "error:|error " "$B/$name.log" | sort -u | head -20
    return 1
  fi
  grep -E "MarkdownEngineNative/.*warning:" "$B/$name.log" | sort -u | head -10
  return 0
}

OUT="$B/selftest"
if [ "${1:-}" = "--device" ] || [ "${1:-}" = "--register" ] || [ "${1:-}" = "--touch" ]; then
  T="$(mktemp)"
  xcrun devicectl list devices --json-output "$T" >/dev/null
  ID="$(python3 -c 'import json, sys
d = [x for x in json.load(open(sys.argv[1]))["result"]["devices"]
     if x.get("connectionProperties", {}).get("pairingState") == "paired" and x.get("hardwareProperties", {}).get("platform") in ("iOS", "iPadOS")]
print(d[0]["hardwareProperties"]["udid"] if len(d) == 1 else "")' "$T")"
  WIRED="$(python3 -c 'import json, sys
print(sum(x.get("connectionProperties", {}).get("transportType") == "wired" for x in json.load(open(sys.argv[1]))["result"]["devices"]))' "$T")"
  rm -f "$T"
  if [ -z "$ID" ]; then echo "要恰好接着一台配对过的 iPhone / iPad"; exit 1; fi
  if [ "$1" = "--touch" ]; then
    # Over Wi-Fi the test runner is cut off before it starts (exit code 74).
    if [ "$WIRED" = 0 ]; then echo "触摸测试要用数据线接着手机（现在走的是 Wi-Fi）"; exit 1; fi
    rm -rf "$B/touch.xcresult"
    xcodebuild -project MdDemoIOS.xcodeproj -scheme MdDemoIOSTouch -configuration Debug -destination "id=$ID" -derivedDataPath "$B/device" \
      -collect-test-diagnostics never -resultBundlePath "$B/touch.xcresult" ${2:+"-only-testing:MdDemoIOSTouch/TouchTests/$2"} test >"$B/touch.log" 2>&1
    rc=$?
    grep -E "error:|Test Case.*(passed|failed|skipped)|Executed [0-9]+ tests|Testing failed|TEST (SUCCEEDED|FAILED)" "$B/touch.log" | sed -E 's/^.*TouchTests.swift:/TouchTests.swift:/' | awk '!seen[$0]++' | head -60
    echo "截图在 $B/touch.xcresult（Xcode 打开），全文 $B/touch.log"
    exit $rc
  fi
  if [ "$1" = "--register" ]; then
    build device "id=$ID" -allowProvisioningUpdates -allowProvisioningDeviceRegistration || exit 1
  else
    build device "id=$ID" || exit 1
  fi
  BID=tech.xvanturing.MdDemoIOS
  xcrun devicectl device install app --device "$ID" "$B/device/Build/Products/Debug-iphoneos/MdDemoIOS.app" >/dev/null || exit 1
  rm -rf "$OUT-device"
  RUN="$(uuidgen)"
  # --console: until the app quits by itself; 60 seconds at most.
  xcrun devicectl device process launch --device "$ID" --terminate-existing --console \
    --environment-variables '{"MDDEMO_SELFTEST":"device","MDDEMO_FONTS":"1","MDDEMO_RUN":"'"$RUN"'"}' "$BID" >"$B/device-run.log" 2>&1 &
  run=$!
  i=0
  while kill -0 "$run" 2>/dev/null && [ "$i" -lt 60 ]; do i=$((i + 1)); sleep 1; done
  kill "$run" 2>/dev/null
  if grep -q 'failed to launch' "$B/device-run.log"; then
    echo "App 没能启动（$B/device-run.log）："
    grep -E 'NSLocalizedFailureReason' "$B/device-run.log" | head -1 | cut -c1-400
    if grep -q 'trusted by the user' "$B/device-run.log"; then echo "在手机的「设置 › 通用 › VPN 与设备管理」里信任开发者证书后再跑"; fi
    exit 1
  fi
  xcrun devicectl device copy from --device "$ID" --domain-type appDataContainer --domain-identifier "$BID" \
    --source tmp/selftest --destination "$OUT-device" >/dev/null 2>&1 || { echo "没拿到报告（$B/device-run.log）"; exit 1; }
  if ! grep -q "run $RUN" "$OUT-device/report.txt"; then echo "拿到的是旧报告，这次没有跑成（$B/device-run.log）"; exit 1; fi
  grep -Ev '^✓' "$OUT-device/report.txt"
  echo "截图：$OUT-device"
  if grep -q 'terminated due to signal' "$B/device-run.log"; then
    echo "App 崩溃了：$(grep 'terminated due to signal' "$B/device-run.log")（$B/device-run.log）"
    exit 1
  fi
  grep -q 'all passed' "$OUT-device/report.txt" || { echo "有测试失败"; exit 1; }
  echo "全部通过"
  exit 0
fi

pids=""
if [ "${1:-}" != "--quick" ]; then
  build device 'generic/platform=iOS' CODE_SIGNING_ALLOWED=NO &
  pids="$pids $!"
  build simulator 'generic/platform=iOS Simulator' ARCHS=arm64 CODE_SIGNING_ALLOWED=NO &
  pids="$pids $!"
fi
build catalyst 'generic/platform=macOS,variant=Mac Catalyst' ARCHS=arm64 PRODUCT_BUNDLE_IDENTIFIER=tech.xvanturing.MdDemoIOS.selftest \
  CODE_SIGN_STYLE=Manual || exit 1
for p in $pids; do wait "$p" || failed=1; done

rm -rf "$OUT"
mkdir -p "$OUT"
APP="$B/catalyst/Build/Products/Debug-maccatalyst/MdDemoIOS.app"
# -g: in the background, without taking the focus.
open -g -n "$APP" --env MDDEMO_SELFTEST="$OUT" --stderr "$OUT/stderr.log" --args -ApplePersistenceIgnoreState YES -NSApplicationCrashOnExceptions YES
i=0
until grep -q '^ios api:' "$OUT/report.txt" 2>/dev/null; do
  i=$((i + 1))
  if [ "$i" -gt 45 ]; then
    echo "自测没跑完，停在这一步之后："
    tail -3 "$OUT/report.txt" 2>/dev/null
    grep -v ApplePersistence "$OUT/stderr.log" 2>/dev/null | tail -10
    pid="$(pgrep -f "$APP/Contents/MacOS/MdDemoIOS" | head -1)"
    if [ -n "$pid" ]; then
      sample "$pid" 1 -file "$OUT/sample.txt" >/dev/null 2>&1
      kill "$pid"
      echo "调用栈：$OUT/sample.txt"
    fi
    exit 1
  fi
  sleep 1
done
grep -Ev '^✓' "$OUT/report.txt"
grep -q 'all passed' "$OUT/report.txt" || failed=1
echo "截图：$OUT"
if [ "$failed" -ne 0 ]; then
  echo "有测试失败"
  exit 1
fi
echo "全部通过"
