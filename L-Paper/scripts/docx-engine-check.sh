#!/bin/sh
# Check the Word mode's editor adapter (ui/docx/engine.js over SuperDoc) in headless Chrome.
#   sh scripts/docx-engine-check.sh            all checks; exit 0 only if every one passes
#   sh scripts/docx-engine-check.sh probe F.js evaluate F.js (an async function body) in the test page
# Needs: ui/vendor/docx-engine (sh scripts/fetch-docx-engine.sh), cargo examples
# (cargo build -p pc-core --examples), Node >= 22, Chrome. Synthetic fixtures only, in a temp dir.
set -e
HERE="$(cd "$(dirname "$0")/.." && pwd)"
EX="$HERE/target/debug/examples"
[ -f "$HERE/ui/vendor/docx-engine/superdoc.min.js" ] || sh "$HERE/scripts/fetch-docx-engine.sh"
[ -x "$EX/docx_fixtures" ] && [ -x "$EX/docx_patch" ] || (cd "$HERE" && cargo build -p pc-core --examples)
FIX="$(mktemp -d)"
trap 'rm -rf "$FIX"' EXIT
"$EX/docx_fixtures" "$FIX" >/dev/null
MODE="${1:-check}"
# The driver starts its own static server on a free port and Chrome, and stops both on exit.
node "$HERE/scripts/docx-engine-check/driver.mjs" "$HERE/ui" "$FIX" "$EX" "$MODE" "$2"
