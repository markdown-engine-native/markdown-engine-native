#!/bin/bash
# 下载网页端随包的开源字体到 web/fonts/（都是 SIL OFL 1.1，可以随 App 分发），并写 web/fonts/fonts.json。
# 只在第一次、或字体版本变了时运行一次（要联网）；之后网页端直接用这些文件。
#   英文：Inter（可变字重，含斜体）  等宽：JetBrains Mono  中文：Noto Sans SC（思源黑体）
#   符号：Noto Sans Symbols 2（几何图形、箭头、勾号这类前几种字体没有的符号，缺字时用它）
#   其他文字：阿拉伯文（也用于波斯文、乌尔都文）、希伯来文、泰文、老挝文、高棉文、缅甸文、天城文（印地文）、
#   孟加拉文、泰米尔文、格鲁吉亚文、亚美尼亚文的 Noto Sans，共约 4.4 MB；文档里用到哪种文字才加载哪个。
# 中文字体完整版约 17 MB，另外用 fonttools（uvx 临时运行，不装进系统）裁出常用字版（GB 2312 的 6763 个汉字 +
# 标点符号，约 4~5 MB），默认加载常用字版；宿主可以选完整版（bundled: { cjkFull: true }）。
# 文件取自 google/fonts 仓库的固定提交，下载后核对 SHA-256。兼容 macOS 自带的 bash 3.2。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/web/fonts"
COMMIT=ea38d571f5afd617cab890d5e86377c75ced3e99
BASE="https://raw.githubusercontent.com/google/fonts/$COMMIT/ofl"
mkdir -p "$OUT"

fetch() { # 远程路径 本地文件名 SHA-256
  local dest="$OUT/$2"
  if [ -f "$dest" ] && [ "$(shasum -a 256 "$dest" | cut -d' ' -f1)" = "$3" ]; then
    echo "已有：$2"
    return
  fi
  echo "下载：$2"
  curl -fL --retry 3 -o "$dest.part" "$BASE/$1"
  local got
  got="$(shasum -a 256 "$dest.part" | cut -d' ' -f1)"
  if [ "$got" != "$3" ]; then
    rm -f "$dest.part"
    echo "校验失败：$2（$got）" >&2
    exit 1
  fi
  mv "$dest.part" "$dest"
}

fetch 'inter/Inter%5Bopsz,wght%5D.ttf' Inter.ttf 29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031
fetch 'inter/Inter-Italic%5Bopsz,wght%5D.ttf' Inter-Italic.ttf acd98e64795781b2058f07b18475e0ecee2a0fe2b42a49e2f9e37d0d6bf66ce6
fetch 'jetbrainsmono/JetBrainsMono%5Bwght%5D.ttf' JetBrainsMono.ttf 48715a42ec242c21e9f02692891e147d022299a52e48d5e413e1a942193ffeda
fetch 'notosanssc/NotoSansSC%5Bwght%5D.ttf' NotoSansSC.ttf a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da
fetch 'notosanssymbols2/NotoSansSymbols2-Regular.ttf' NotoSansSymbols2.ttf 7d5fb73b7ca67a6798101741f5d280a3d016a56a197afcd4199dbb57b4b82a21
# 其他文字：文件名 SHA-256（远程目录是小写的 notosans<文字>）
SCRIPTS='Arabic 63111b5b2e074dd48cc67692e0a2726d86ee94c1c37fe8598257b7b4e87e869e
Hebrew 7ef36a2c3593758cdb622e1bdef4f84523e92fbc3ccc667438dd80ff54c2de88
Thai 5a1c559bb539583c8a1fd99d1c5b9491e5e14478c9cd2bd0970d5c3096cc9ef8
Lao 9608b94603a82d09a8038946f9775242f99e3b3459b7f1e4d5b335b578cd7ab3
Khmer f37a8431a0c5d5ed2f81a767417546aca576a81fb7eff9c924d46aecf828f2ca
Myanmar 7abbbfbe2514105d7ce94937aee3feb2ba89b73a256c8b77b5866bd9b83e32ec
Devanagari 14ec4af41f27482216d1c2229f417ff9b1425e1babb014e57d1d40d03229853e
Bengali dcd42978094e584a849c84a51450eeac40c8826057d566ea6d4b9627a403a05a
Tamil aa3a9b321f4b0bb2c40203ffbde9af89713227866e0e13f76e5b9eeea727cf88
Georgian dc591156f36842d38996c4a7a17fee9bb58e45da3e2cac7a31b7d33de700adb9
Armenian 0870908d8318435a5daf1cd280ae15063f990cd9ad60f3e94c734ce9e1ffef71'
SCRIPT_DIRS=''
while read -r name sum; do
  dir="notosans$(echo "$name" | tr '[:upper:]' '[:lower:]')"
  fetch "$dir/NotoSans$name%5Bwdth,wght%5D.ttf" "NotoSans$name.ttf" "$sum"
  SCRIPT_DIRS="$SCRIPT_DIRS $dir"
done <<EOF_SCRIPTS
$SCRIPTS
EOF_SCRIPTS

for f in inter jetbrainsmono notosanssc notosanssymbols2 $SCRIPT_DIRS; do
  [ -f "$OUT/OFL-$f.txt" ] || curl -fsSL --retry 3 -o "$OUT/OFL-$f.txt" "$BASE/$f/OFL.txt"
done

# 常用字版：GB 2312 能编码的全部字符（汉字、全角标点、拉丁和希腊字母）+ 常用标点与符号。
SUB="$OUT/NotoSansSC-common.ttf"
if [ ! -f "$SUB" ] || [ "$OUT/NotoSansSC.ttf" -nt "$SUB" ]; then
  echo "裁出常用字版（fonttools）……"
  CHARS="$OUT/.common-chars.txt"
  python3 - "$CHARS" <<'PY'
import sys
chars = set(chr(c) for c in range(0x20, 0x7f))
for hi in range(0xA1, 0xF8):
    for lo in range(0xA1, 0xFF):
        try:
            chars.update(bytes([hi, lo]).decode('gb2312'))
        except UnicodeDecodeError:
            pass
for lo, hi in [(0x2000, 0x206f), (0x3000, 0x303f), (0xff00, 0xffef), (0x2190, 0x21ff), (0x2460, 0x24ff), (0x25a0, 0x25ff), (0x00a0, 0x00ff)]:
    chars.update(chr(c) for c in range(lo, hi + 1))
open(sys.argv[1], 'w', encoding='utf-8').write(''.join(sorted(chars)))
PY
  uvx --from fonttools pyftsubset "$OUT/NotoSansSC.ttf" --text-file="$CHARS" --layout-features='*' \
    --name-IDs='*' --name-legacy --name-languages='*' --notdef-outline --output-file="$SUB"
  rm -f "$CHARS"
fi

cat > "$OUT/fonts.json" <<'JSON'
{
  "fonts": [
    { "file": "Inter.ttf", "role": "latin" },
    { "file": "Inter-Italic.ttf", "role": "latin" },
    { "file": "JetBrainsMono.ttf", "role": "mono" },
    { "file": "NotoSansSC-common.ttf", "role": "cjk", "full": "NotoSansSC.ttf" },
    { "file": "NotoSansSymbols2.ttf", "role": "symbols" },
    { "file": "NotoSansArabic.ttf", "role": "script", "script": "arabic" },
    { "file": "NotoSansHebrew.ttf", "role": "script", "script": "hebrew" },
    { "file": "NotoSansThai.ttf", "role": "script", "script": "thai" },
    { "file": "NotoSansLao.ttf", "role": "script", "script": "lao" },
    { "file": "NotoSansKhmer.ttf", "role": "script", "script": "khmer" },
    { "file": "NotoSansMyanmar.ttf", "role": "script", "script": "myanmar" },
    { "file": "NotoSansDevanagari.ttf", "role": "script", "script": "devanagari" },
    { "file": "NotoSansBengali.ttf", "role": "script", "script": "bengali" },
    { "file": "NotoSansTamil.ttf", "role": "script", "script": "tamil" },
    { "file": "NotoSansGeorgian.ttf", "role": "script", "script": "georgian" },
    { "file": "NotoSansArmenian.ttf", "role": "script", "script": "armenian" }
  ]
}
JSON
du -h "$OUT"/*.ttf
echo "完成：$OUT"
