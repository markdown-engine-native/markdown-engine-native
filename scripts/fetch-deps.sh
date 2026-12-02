#!/bin/bash
# 第一次编译前，在 Mac 上运行一次：下载 Rust 依赖并生成 Cargo.lock（走这台 Mac 的网络）。
# 之后的编译都用 --offline，不再联网。依赖变了（Cargo.toml 改了）要再运行一次。
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo fetch
echo "依赖已下载，Cargo.lock 已生成。"
