#!/usr/bin/env bash
# 安裝／管理 L-Chron 背景排程的 macOS launchd 設定（LaunchAgent）。
# 每 15 分鐘執行一次 `lorechron-cli due`（沒有任何參數）：到期的來源、提醒、摘要。
# 只動 LaunchAgent 設定與記錄檔，不碰任何私人資料。
#
# 用法：
#   scripts/install-chron-schedule.sh [選項]
#
# 選項：
#   --skip-build   略過 release 編譯，沿用上次安裝的執行檔
#   --dry-run      只印出 plist，不寫檔、不載入、不編譯
#   --uninstall    卸載並移除 LaunchAgent plist
#   --status       查看 launchctl 狀態與最近紀錄
#   -h, --help     顯示此說明
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
LABEL="com.loreforge.lorechron.due"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG_DIR="$HOME/Library/Caches/LoreForge/chron"
LOG_FILE="$LOG_DIR/due.log"
# The job runs a copy outside the build folder: cleaning target/ must not stop it.
BUILT="${CARGO_TARGET_DIR:-$REPO_DIR/L-Chron/target}/release/lorechron-cli"
BIN="$HOME/Library/Application Support/LoreChron/bin/lorechron-cli"
UID_NUM="$(id -u)"
INTERVAL=900

SKIP_BUILD=0
DRY_RUN=0
ACTION="install"

usage() {
  sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
}

xml_escape() {
  local s="$1"
  s="${s//&/&amp;}"
  s="${s//</&lt;}"
  s="${s//>/&gt;}"
  printf '%s' "$s"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    --uninstall) ACTION="uninstall"; shift ;;
    --status) ACTION="status"; shift ;;
    -h|--help) usage; exit 0 ;;
    *)
      echo "不認得的選項：$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

print_plist() {
  local bin_xml repo_xml log_xml
  bin_xml="$(xml_escape "$BIN")"
  repo_xml="$(xml_escape "$REPO_DIR")"
  log_xml="$(xml_escape "$LOG_FILE")"
  cat <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>${LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>${bin_xml}</string>
    <string>due</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${repo_xml}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
  </dict>
  <key>StartInterval</key>
  <integer>${INTERVAL}</integer>
  <key>ProcessType</key>
  <string>Background</string>
  <key>LowPriorityIO</key>
  <true/>
  <key>StandardOutPath</key>
  <string>${log_xml}</string>
  <key>StandardErrorPath</key>
  <string>${log_xml}</string>
</dict>
</plist>
EOF
}

if [[ "$DRY_RUN" -eq 1 ]]; then
  print_plist
  exit 0
fi

if [[ "$ACTION" == "uninstall" ]]; then
  launchctl bootout "gui/$UID_NUM" "$PLIST" 2>/dev/null || true
  if [[ -f "$PLIST" ]]; then
    rm -f "$PLIST"
    echo "已卸載並移除排程：$PLIST"
  else
    echo "排程設定檔不存在（已確認卸載）：$PLIST"
  fi
  exit 0
fi

if [[ "$ACTION" == "status" ]]; then
  echo "=== 排程設定檔 ==="
  if [[ -f "$PLIST" ]]; then
    echo "${PLIST}（已安裝）"
  else
    echo "${PLIST}（尚未安裝）"
  fi
  echo ""
  echo "=== launchctl 狀態 ==="
  if ! launchctl print "gui/${UID_NUM}/${LABEL}" 2>/dev/null; then
    echo "（目前未載入 ${LABEL}）"
  fi
  echo ""
  echo "=== 最近執行紀錄（${LOG_FILE}）==="
  if [[ -f "$LOG_FILE" ]]; then
    tail -n 40 "$LOG_FILE"
  else
    echo "（尚無紀錄檔）"
  fi
  exit 0
fi

# 編譯後複製到固定位置（--skip-build 時沿用上次安裝的執行檔）
if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "正在編譯 lorechron-cli（release）..."
  cargo build --release --manifest-path "$REPO_DIR/L-Chron/Cargo.toml" -p ch-cli
  mkdir -p "$(dirname "$BIN")"
  cp "$BUILT" "$BIN.new" && mv "$BIN.new" "$BIN"
elif [[ ! -x "$BIN" ]]; then
  echo "還沒有安裝過執行檔（${BIN}），不能用 --skip-build；請拿掉它再裝一次。" >&2
  exit 1
fi

mkdir -p "$HOME/Library/LaunchAgents" "$LOG_DIR"
print_plist > "$PLIST"

launchctl bootout "gui/$UID_NUM" "$PLIST" 2>/dev/null || true
launchctl bootstrap "gui/$UID_NUM" "$PLIST"

# 確認真的裝好了：設定檔在，而且 launchd 認得它（L-Chron 的設定頁也是看這個檔案）
if [[ ! -f "$PLIST" ]] || ! launchctl print "gui/${UID_NUM}/${LABEL}" >/dev/null 2>&1; then
  echo "排程沒有裝好：${PLIST}（用 --status 查看）" >&2
  exit 1
fi

cat <<EOF

✔ 已安裝並載入 L-Chron 背景排程
  頻率：每 15 分鐘（到期的來源、提醒、摘要）
  設定檔：${PLIST}
  執行檔：${BIN}

手動立即試跑：
  "${BIN}" due
透過 launchd 立即觸發：
  launchctl kickstart -k "gui/${UID_NUM}/${LABEL}"
查看狀態與紀錄：
  "${REPO_DIR}/scripts/install-chron-schedule.sh" --status
紀錄檔：${LOG_FILE}
解除安裝：
  "${REPO_DIR}/scripts/install-chron-schedule.sh" --uninstall
EOF
