#!/bin/bash
# 编出网页用的引擎 web/dist/mdcore.wasm 和 mdcore-full.wasm（wasm32-unknown-unknown，导出的就是 C 接口 md_*）。
# 离线编译（依赖用 ~/.cargo 的缓存，第一次先运行 scripts/fetch-deps.sh）；需要 `rustup target add wasm32-unknown-unknown`。
# 装了 binaryen 的 wasm-opt 时再压一遍体积（可选）。源码没变时 cargo 不重编、文件不重写。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT" || exit 1

# 两个版本：mdcore.wasm（标准版，默认）不带泰文、老挝文、高棉文、缅甸文的分词词典；mdcore-full.wasm（完整版）
# 带上（Cargo 特性 complex-scripts，多约 1.8 MB，这几种文字才能在词之间换行）。从右往左的文字两个版本都有。
# cdylib 只在这里要：Cargo.toml 里不加，免得别的平台多编一份动态库。
build() { # 输出文件名 cargo 的特性参数…
  local name="$1"
  shift
  cargo rustc --profile dist --offline -p markdown-engine-native --lib --target wasm32-unknown-unknown --crate-type cdylib --quiet "$@"
  local src="$ROOT/target/wasm32-unknown-unknown/dist/mdcore.wasm"
  local out="$ROOT/web/dist/$name"
  mkdir -p "$ROOT/web/dist"
  if command -v wasm-opt >/dev/null 2>&1; then
    wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals "$src" -o "$out.new"
  else
    cp "$src" "$out.new"
  fi
  if [ -f "$out" ] && cmp -s "$out" "$out.new"; then
    rm -f "$out.new"
    echo "没有改动：${out}"
  else
    mv "$out.new" "$out"
    echo "${out}（$(wc -c < "$out" | tr -d ' ') 字节，gzip 后 $(gzip -9c "$out" | wc -c | tr -d ' ') 字节）"
  fi
}
build mdcore.wasm --no-default-features
build mdcore-full.wasm
