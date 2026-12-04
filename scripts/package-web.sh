#!/bin/bash
# 打出网页包 target/web-package/markdown-engine-native-web-<tag>.tar.gz（和 .sha256），给 GitHub Release 附带，
# 让没有 Rust 工具链的环境（CI、Docker、GitHub Pages）直接下载用。解开就是 web/ 的内容：
#   src/  dist/mdcore.wasm（标准版）  dist/mdcore-full.wasm（完整版，多泰文等的分词词典）  index.d.ts  package.json  fonts/（fonts.json、OFL 许可证、常用字版等，不带 17 MB 的中文完整版）
# 先运行过 scripts/fetch-web-fonts.sh。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 1
# 用法：scripts/package-web.sh [tag]（默认：当前提交的 tag）。当前源码（web/、引擎核心、依赖版本）不是这个 tag 时，
# 自动在 target/package-src/ 下临时检出 tag 来打。
TAG="${1:-$(git describe --tags --exact-match 2>/dev/null || true)}"
if [ -z "$TAG" ] || ! git rev-parse -q --verify "refs/tags/$TAG" >/dev/null; then
  echo "没有这个 tag：${TAG:-（当前提交没有 tag）}" >&2
  exit 1
fi
PATHS=(web/src web/index.d.ts web/package.json crates Cargo.toml Cargo.lock)
if ! git diff --quiet "$TAG" -- "${PATHS[@]}" || [ -n "$(git status --porcelain -- "${PATHS[@]}")" ]; then
  # 当前源码不是这个 tag：在临时检出里打（字体用这里的 web/fonts/），包照样和 tag 一字不差。
  [ -f web/fonts/fonts.json ] || { echo "没有 web/fonts/：先运行 scripts/fetch-web-fonts.sh" >&2; exit 1; }
  WT="$ROOT/target/package-src/$TAG"
  rm -rf "$WT"
  git worktree prune
  git worktree add -q --detach "$WT" "$TAG"
  mkdir -p "$WT/web/fonts"
  cp -R web/fonts/. "$WT/web/fonts/"
  cp "$ROOT/scripts/package-web.sh" "$WT/scripts/package-web.sh"
  status=0
  bash "$WT/scripts/package-web.sh" "$TAG" || status=$?
  mkdir -p "$ROOT/target/web-package"
  cp "$WT/target/web-package/markdown-engine-native-web-$TAG.tar.gz"* "$ROOT/target/web-package/" 2>/dev/null || true
  git worktree remove --force "$WT"
  exit $status
fi
if [ ! -f web/fonts/fonts.json ]; then
  echo "没有 web/fonts/：先运行 scripts/fetch-web-fonts.sh" >&2
  exit 1
fi
bash scripts/build-web.sh >/dev/null

NAME="markdown-engine-native-web-$TAG"
OUT="$ROOT/target/web-package"
STAGE="$OUT/$NAME"
rm -rf "$STAGE"
mkdir -p "$STAGE/dist" "$STAGE/fonts"
cp -R web/src "$STAGE/src"
cp web/index.d.ts web/full.d.ts web/package.json "$STAGE/"
cp web/dist/mdcore.wasm web/dist/mdcore-full.wasm "$STAGE/dist/"
cp LICENSE-MIT LICENSE-APACHE "$STAGE/"
# fonts.json 里列出的文件（完整版中文字体不带），加上许可证。
python3 - "$ROOT/web/fonts" "$STAGE/fonts" <<'PY'
import json, shutil, sys, os
src, dst = sys.argv[1], sys.argv[2]
data = json.load(open(os.path.join(src, 'fonts.json')))
for f in data['fonts']:
    shutil.copy(os.path.join(src, f['file']), dst)
    f.pop('full', None)  # the whole Chinese font is not in the package
json.dump(data, open(os.path.join(dst, 'fonts.json'), 'w'), indent=2)
for n in os.listdir(src):
    if n.startswith('OFL-'):
        shutil.copy(os.path.join(src, n), dst)
PY
# 文件时间、权限和属主固定，谁在哪份检出里打都一样（检出里文件的权限可能被改过）。
chmod -R u=rwX,go=rX "$STAGE"
find "$STAGE" -exec touch -t 202601010000 {} +
COPYFILE_DISABLE=1 tar -C "$STAGE" --no-xattrs --no-acls --no-mac-metadata --uid 0 --gid 0 --uname root --gname root -cf - . | gzip -9n > "$OUT/$NAME.tar.gz"
( cd "$OUT" && shasum -a 256 "$NAME.tar.gz" > "$NAME.tar.gz.sha256" )
rm -rf "$STAGE"
echo "$OUT/$NAME.tar.gz（$(wc -c < "$OUT/$NAME.tar.gz" | tr -d ' ') 字节）"
cat "$OUT/$NAME.tar.gz.sha256"
