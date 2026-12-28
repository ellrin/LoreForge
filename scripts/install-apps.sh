#!/bin/zsh
# 編譯 LoreForge 的 Mac App、安裝並放進 Dock。
#
#   scripts/install-apps.sh                     全部 12 個：L-Paper L-Slide L-Brain L-Reader L-Echo L-Shelf L-Deck
#                                               L-Chron L-Council L-Course L-Lab L-Control
#   scripts/install-apps.sh L-Slide ...   只做指定的 App
#   scripts/install-apps.sh --no-dock ...       不動 Dock
#
# Tauri App（L-Deck 以外的全部）裝到 /Applications（LOREFORGE_APPS_DIR 可換位置），
# L-Deck 用它自己的 build.sh 裝到 ~/Applications。安裝前會先結束正在執行的舊版。
# L-Course 會先編譯網頁（L-Course/web 的 npm ci、npm run build）。
# 一個 App 失敗不會停下其他的；最後列出失敗的。
# Dock：每個 App 一個項目；名稱相同但指向別的位置（例如舊的編譯資料夾）的項目會被換掉，
# 其他項目不動。
# 簽章：鑰匙圈裡有「LoreForge Local」簽章憑證（本機自己做的，做法在本檔最後）就用它簽，
# App 的身分固定，麥克風、個人聲音、鑰匙圈的允許在重裝後都還在；沒有就用 ad-hoc
# （每次重裝系統都當成新的 App，會再問一次）。可以用 LOREFORGE_SIGN 換成別的憑證名稱。
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)

dock=1
apps=()
for a in "$@"; do
  case $a in
    --no-dock) dock=0 ;;
    -h|--help) sed -n '2,/^set /{/^#/p;}' "$0"; exit 0 ;;
    L-Paper|L-Slide|L-Brain|L-Reader|L-Echo|L-Shelf|L-Deck|L-Chron|L-Council|L-Course|L-Lab|L-Control) apps+=$a ;;
    *) echo "不認得的 App：$a" >&2; exit 2 ;;
  esac
done
(( ${#apps} )) || apps=(L-Paper L-Slide L-Brain L-Reader L-Echo L-Shelf L-Deck L-Chron L-Council L-Course L-Lab L-Control)

sign_id=${LOREFORGE_SIGN:-LoreForge Local}
security find-identity -p codesigning 2>/dev/null | grep -qF "\"$sign_id\"" || sign_id=""
[[ -n $sign_id ]] || echo "（沒有「LoreForge Local」簽章憑證：用 ad-hoc 簽章，重裝後權限會再問一次）"

# 先簽 App 裡其他的執行檔（語音小程式），最後簽 App 本身。
sign_app() {
  [[ -n $sign_id ]] || return 0
  local app=$1 f
  for f in "$app"/Contents/MacOS/*(N.) "$app"/Contents/Resources/**/*(N.); do
    [[ $f == "$app/Contents/MacOS/$(defaults read "$app/Contents/Info" CFBundleExecutable)" ]] && continue
    file -b "$f" | grep -q "Mach-O" || continue
    codesign --force --sign "$sign_id" --timestamp=none "$f"
  done
  codesign --force --sign "$sign_id" --timestamp=none "$app"
}

quit() { osascript -e "tell application id \"$1\" to quit" >/dev/null 2>&1 || true; }

# 改名前的 App 名稱：同一個 App（bundle id 沒變），安裝新名稱時把舊的那份移掉，Dock 上的舊圖示原地換成新的。
typeset -A old_name=(L-Paper PaperComposer L-Slide SlideComposer L-Brain KnowledgeBase L-Reader LoreReader L-Echo LoreEcho L-Shelf LoreShelf L-Deck NeonDeck L-Chron LoreChron L-Council LoreCouncil L-Course LoreCourse L-Lab LoreLab)

apps_dir=${LOREFORGE_APPS_DIR:-/Applications}

# 編譯並安裝一個 App。在自己的子 shell 裡跑，失敗只停這一個。
install_one() {
  local a=$1 id
  if [[ $a == L-Deck ]]; then
    (cd "$root/L-Deck" && ./build.sh install)
    rm -rf "$HOME/Applications/${old_name[$a]}.app"
    return
  fi
  if [[ $a == L-Course ]]; then
    (cd "$root/$a/web" && npm ci && npm run build)
  fi
  id=$(sed -n 's/.*"identifier": *"\([^"]*\)".*/\1/p' "$root/$a/apps/desktop/tauri.conf.json")
  (cd "$root/$a/apps/desktop" && cargo tauri build --bundles app)
  quit "$id"
  sleep 1
  rm -rf "$apps_dir/$a.app"
  # an app without an older name (L-Control): "$apps_dir/.app" is nothing
  [[ -z ${old_name[$a]:-} ]] || rm -rf "$apps_dir/${old_name[$a]}.app"
  cp -R "$root/$a/target/release/bundle/macos/$a.app" "$apps_dir/"
  sign_app "$apps_dir/$a.app"
  [[ $apps_dir != /Applications ]] ||
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$apps_dir/$a.app" >/dev/null 2>&1 || true
  echo "✔ $apps_dir/$a.app"
}

installed=()
failed=()
for a in $apps; do
  echo "== $a"
  # 不能寫在 if 或 || 裡：那樣子 shell 裡的 set -e 不會生效。
  set +e
  (set -e; install_one $a)
  rc=$?
  set -e
  if (( rc )); then
    echo "✘ $a 失敗" >&2
    failed+=$a
  elif [[ $a == L-Deck ]]; then
    installed+="$HOME/Applications/L-Deck.app"
  else
    installed+="$apps_dir/$a.app"
  fi
done

if (( dock && ${#installed} )); then
  # Dock 的設定是 plist：匯出、改 persistent-apps、匯入、重新啟動 Dock。
  defaults export com.apple.dock - | python3 -I -c '
import plistlib, sys, urllib.parse, os
apps = sys.argv[1:]
d = plistlib.loads(sys.stdin.buffer.read())
items = d.setdefault("persistent-apps", [])
def url(p): return "file://" + urllib.parse.quote(p.rstrip("/") + "/")
def name(it): return it.get("tile-data", {}).get("file-label", "")
old = {"L-Paper": "PaperComposer", "L-Slide": "SlideComposer", "L-Brain": "KnowledgeBase", "L-Reader": "LoreReader",
    "L-Echo": "LoreEcho", "L-Shelf": "LoreShelf", "L-Deck": "NeonDeck", "L-Chron": "LoreChron", "L-Council": "LoreCouncil", "L-Course": "LoreCourse", "L-Lab": "LoreLab"}
def tile(label, u): return {"tile-type": "file-tile", "tile-data": {"file-label": label,
    "file-data": {"_CFURLString": u, "_CFURLStringType": 15}}}
for path in apps:
    label = os.path.basename(path)[:-4]
    want = url(path)
    out, found = [], False
    for it in items:
        u = it.get("tile-data", {}).get("file-data", {}).get("_CFURLString", "")
        if u == want and not found:
            found = True
        elif name(it) in (label, old.get(label, label)) or u == want:
            # Same app at another place (an old build folder) or a duplicate:
            # the first one becomes a fresh tile in the same spot, the rest go.
            print(f"  Dock：換掉舊的 {label}（{urllib.parse.unquote(u)}）", file=sys.stderr)
            if found:
                continue
            it, found = tile(label, want), True
        out.append(it)
    if not found:
        out.append(tile(label, want))
        print(f"  Dock：加入 {label}", file=sys.stderr)
    items[:] = out
sys.stdout.buffer.write(plistlib.dumps(d))
' $installed | defaults import com.apple.dock -
  killall Dock
fi
if (( ${#failed} )); then
  echo "失敗：$failed（看上面的訊息，修好後只裝這幾個：scripts/install-apps.sh $failed）" >&2
  exit 1
fi
echo "完成。"

# 做一張「LoreForge Local」簽章憑證（每台 Mac 一次；自簽，不用開發者帳號，私鑰只在鑰匙圈）：
#   cat > /tmp/lf.cfg <<'EOF'
#   [req]
#   distinguished_name = dn
#   x509_extensions = ext
#   prompt = no
#   [dn]
#   CN = LoreForge Local
#   [ext]
#   basicConstraints = critical,CA:false
#   keyUsage = critical,digitalSignature
#   extendedKeyUsage = critical,codeSigning
#   EOF
#   /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -keyout /tmp/lf.key -out /tmp/lf.pem -days 3650 -config /tmp/lf.cfg
#   /usr/bin/openssl pkcs12 -export -inkey /tmp/lf.key -in /tmp/lf.pem -name "LoreForge Local" -out /tmp/lf.p12 -passout pass:tmp
#   security import /tmp/lf.p12 -k ~/Library/Keychains/login.keychain-db -P tmp -T /usr/bin/codesign
#   rm /tmp/lf.key /tmp/lf.p12 /tmp/lf.cfg /tmp/lf.pem
