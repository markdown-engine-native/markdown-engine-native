#!/bin/bash
# 网页端的测试（在 Mac 上，用本机的 Google Chrome 无界面模式和 node 22+，不装任何东西）：
#   编出 web/dist/mdcore.wasm → 在 127.0.0.1 上起一个只给本机用的静态服务 → Chrome 打开 web/test/index.html，
#   跑浏览器里的单元检查、宿主接口检查、tests/editing/*.cases（真实按键 / 输入法事件送进视图），出截图到 target/web-test/。
# 参数原样交给 web/test/run.mjs（如 --suites cases --only 标题里的字 --verbose）。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
bash "$ROOT/scripts/build-web.sh" >/dev/null
node "$ROOT/web/test/run.mjs" "$@"
