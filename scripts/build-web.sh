#!/bin/bash
# 编出网页用的引擎 web/dist/mdcore.wasm（wasm32-unknown-unknown，导出的就是 C 接口 md_*）。
# 离线编译（依赖用 ~/.cargo 的缓存，第一次先运行 scripts/fetch-deps.sh）；需要 `rustup target add wasm32-unknown-unknown`。
# 装了 binaryen 的 wasm-opt 时再压一遍体积（可选）。源码没变时 cargo 不重编、文件不重写。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT" || exit 1

# cdylib 只在这里要：Cargo.toml 里不加，免得别的平台多编一份动态库。
cargo rustc --profile dist --offline -p mdcore --lib --target wasm32-unknown-unknown --crate-type cdylib --quiet

SRC="$ROOT/target/wasm32-unknown-unknown/dist/mdcore.wasm"
OUT="$ROOT/web/dist/mdcore.wasm"
mkdir -p "$ROOT/web/dist"
if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals "$SRC" -o "$OUT.new"
else
  cp "$SRC" "$OUT.new"
fi
if [ -f "$OUT" ] && cmp -s "$OUT" "$OUT.new"; then
  rm -f "$OUT.new"
  echo "没有改动：${OUT}"
else
  mv "$OUT.new" "$OUT"
  echo "${OUT}（$(wc -c < "$OUT" | tr -d ' ') 字节，gzip 后 $(gzip -9c "$OUT" | wc -c | tr -d ' ') 字节）"
fi
