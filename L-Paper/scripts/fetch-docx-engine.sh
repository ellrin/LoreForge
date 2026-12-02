#!/bin/sh
# The Word mode's editor (docs/word-mode.md): SuperDoc 1.47.2, AGPL-3.0, the
# last release without the proprietary @superdoc/docx-engine. Not kept in the
# repository: this fetches the pinned package from the npm registry, checks its
# sha256 and copies the standalone build into ui/vendor/docx-engine/
# (gitignored). Run once after a clone; the desktop build bundles ui/.
#
#   sh scripts/fetch-docx-engine.sh
set -e
VERSION=1.47.2
PATCH=cjk-layout-1
STAMP="$VERSION+$PATCH"
SHA256=12d9ab6178b8082949bbe3171ab395e38b9eec3594ea28f782e9d8fdc18f2125
RAW_JS_SHA256=5898d2a2f77e791841d540084b75d012a7005ed79e3b2293f9a6dafcfb908a8f
HERE="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$HERE/ui/vendor/docx-engine"
if [ -f "$DEST/superdoc.min.js" ] && [ "$(cat "$DEST/VERSION" 2>/dev/null)" = "$STAMP" ]; then
  echo "docx-engine $STAMP already in $DEST"
  exit 0
fi
HAVE_RAW=0
if [ -f "$DEST/superdoc.min.js" ] && [ "$(shasum -a 256 "$DEST/superdoc.min.js" | cut -d' ' -f1)" = "$RAW_JS_SHA256" ]; then
  HAVE_RAW=1
fi
if [ "$HAVE_RAW" = 0 ]; then
  TMP="$(mktemp -d)"
  trap 'rm -rf "$TMP"' EXIT
  curl -fsSL "https://registry.npmjs.org/superdoc/-/superdoc-$VERSION.tgz" -o "$TMP/p.tgz"
  GOT="$(shasum -a 256 "$TMP/p.tgz" | cut -d' ' -f1)"
  if [ "$GOT" != "$SHA256" ]; then
    echo "sha256 mismatch: $GOT" >&2
    exit 1
  fi
  tar xzf "$TMP/p.tgz" -C "$TMP"
  mkdir -p "$DEST"
  cp "$TMP/package/dist/superdoc.min.js" "$TMP/package/dist/style.css" "$TMP/package/LICENSE" "$DEST/"
fi
node "$HERE/scripts/patch-docx-engine.mjs" "$DEST/superdoc.min.js"
cat > "$DEST/NOTICE.txt" <<NOTE
SuperDoc $VERSION (https://www.npmjs.com/package/superdoc), AGPL-3.0, see LICENSE.
Fetched by scripts/fetch-docx-engine.sh and patched by scripts/patch-docx-engine.mjs ($PATCH:
CJK line-breaking, kinsoku punctuation rules, and CJK/mixed justification alignment).
Its telemetry is switched off by ui/docx/engine.js and blocked by the page's CSP.
NOTE
echo "$STAMP" > "$DEST/VERSION"
echo "docx-engine $STAMP → $DEST"
