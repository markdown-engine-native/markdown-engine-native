#!/bin/bash
# 下载安卓库的第三方依赖（现在是 AndroidSVG，读 SVG 图片用）到本机 Gradle 缓存。
# 只在依赖有变化时运行一次（会联网，走 Maven Central）；之后 scripts/build-android.sh 照样离线编译。
# 用法：bash scripts/fetch-android-deps.sh。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/android"
# 编一次演示 App（不加 --offline）：Gradle 把缺的依赖下载进缓存。
./gradlew --quiet :demo:assembleDebug
echo "依赖已下载到 Gradle 缓存，之后可以离线编译。"
