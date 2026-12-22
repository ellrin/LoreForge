#!/usr/bin/env bash
# 安裝／管理 L-Shelf 離峰自動整理的 macOS launchd 排程（LaunchAgent）。
#
# 用法：
#   scripts/install-shelf-schedule.sh [選項]
#
# 選項：
#   --weekly <0-6> <HH:MM>   每週執行（0=週日 … 6=週六；預設：0 03:00）
#   --daily <HH:MM>          每日執行（24 小時制，例如 03:30）
#   --idle-mins <N>          至少閒置 N 分鐘才執行（預設：20；0 表示不檢查）
#   --hours <HH:MM-HH:MM>    只在這段本地時間內做事，時間一到就停（預設：03:00-06:00；可跨午夜，如 23:00-05:00）
#   --skip-build             略過 release 編譯，沿用上次安裝的執行檔
#   --uninstall              卸載並移除 LaunchAgent plist
#   --status                 查看 launchctl 狀態與最近紀錄
#   -h, --help               顯示此說明
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
LABEL="com.loreforge.loreshelf.auto"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG_DIR="$HOME/Library/Caches/LoreForge/shelf"
LOG_FILE="$LOG_DIR/auto.log"
# The job runs a copy outside the build folder: cleaning target/ must not stop it.
BUILT="${CARGO_TARGET_DIR:-$REPO_DIR/L-Shelf/target}/release/loreshelf-cli"
BIN="$HOME/Library/Application Support/LoreShelf/bin/loreshelf-cli"
UID_NUM="$(id -u)"

MODE="weekly"
WEEKDAY="0"
HOUR="3"
MINUTE="0"
IDLE_MINS="20"
HOURS="03:00-06:00"
SKIP_BUILD=0
ACTION="install"

usage() {
  sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
}

parse_time() {
  local raw="$1"
  if [[ ! "$raw" =~ ^([0-9]{1,2}):([0-9]{2})$ ]]; then
    echo "時間格式錯誤（請用 HH:MM，24 小時制）：$raw" >&2
    exit 2
  fi
  local h=$((10#${BASH_REMATCH[1]}))
  local m=$((10#${BASH_REMATCH[2]}))
  if (( h < 0 || h > 23 || m < 0 || m > 59 )); then
    echo "時間超出範圍（00:00–23:59）：$raw" >&2
    exit 2
  fi
  HOUR="$h"
  MINUTE="$m"
}

# 把 HH:MM-HH:MM 檢查後寫進 HOURS（補零）與 HOURS_START／HOURS_END（從午夜起算的分鐘）。
parse_hours() {
  local raw="$1"
  if [[ ! "$raw" =~ ^([0-9]{1,2}):([0-9]{2})-([0-9]{1,2}):([0-9]{2})$ ]]; then
    echo "時段格式錯誤（請用 HH:MM-HH:MM，24 小時制，例如 03:00-06:00）：$raw" >&2
    exit 2
  fi
  local h1=$((10#${BASH_REMATCH[1]})) m1=$((10#${BASH_REMATCH[2]}))
  local h2=$((10#${BASH_REMATCH[3]})) m2=$((10#${BASH_REMATCH[4]}))
  if (( h1 > 23 || m1 > 59 || h2 > 23 || m2 > 59 )); then
    echo "時段超出範圍（00:00–23:59）：$raw" >&2
    exit 2
  fi
  HOURS_START=$((h1 * 60 + m1))
  HOURS_END=$((h2 * 60 + m2))
  if (( HOURS_START == HOURS_END )); then
    echo "時段的開始和結束不能相同：$raw" >&2
    exit 2
  fi
  HOURS="$(printf '%02d:%02d-%02d:%02d' "$h1" "$m1" "$h2" "$m2")"
}

xml_escape() {
  local s="$1"
  s="${s//&/&amp;}"
  s="${s//</&lt;}"
  s="${s//>/&gt;}"
  printf '%s' "$s"
}

weekday_label() {
  case "$1" in
    0) echo "週日" ;;
    1) echo "週一" ;;
    2) echo "週二" ;;
    3) echo "週三" ;;
    4) echo "週四" ;;
    5) echo "週五" ;;
    6) echo "週六" ;;
    *) echo "週$1" ;;
  esac
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --weekly)
      if [[ $# -lt 3 ]]; then
        echo "--weekly 需要兩個參數：<0-6> <HH:MM>" >&2
        exit 2
      fi
      if [[ ! "$2" =~ ^[0-6]$ ]]; then
        echo "星期參數須為 0–6（0=週日 … 6=週六）：$2" >&2
        exit 2
      fi
      WEEKDAY="$2"
      parse_time "$3"
      MODE="weekly"
      shift 3
      ;;
    --daily)
      if [[ $# -lt 2 ]]; then
        echo "--daily 需要一個參數：<HH:MM>" >&2
        exit 2
      fi
      parse_time "$2"
      MODE="daily"
      shift 2
      ;;
    --idle-mins)
      if [[ $# -lt 2 ]]; then
        echo "--idle-mins 需要一個整數參數：<N>" >&2
        exit 2
      fi
      if [[ ! "$2" =~ ^[0-9]+$ ]]; then
        echo "--idle-mins 必須是非負整數：$2" >&2
        exit 2
      fi
      IDLE_MINS="$2"
      shift 2
      ;;
    --hours)
      if [[ $# -lt 2 ]]; then
        echo "--hours 需要一個參數：<HH:MM-HH:MM>" >&2
        exit 2
      fi
      parse_hours "$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --uninstall)
      ACTION="uninstall"
      shift
      ;;
    --status)
      ACTION="status"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "不認得的選項：$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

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

# 排程的開始時間必須在做事的時段內（時段外 auto 什麼都不做）
parse_hours "$HOURS"
START_MIN=$((10#$HOUR * 60 + 10#$MINUTE))
if (( HOURS_START < HOURS_END )); then
  (( START_MIN >= HOURS_START && START_MIN < HOURS_END )) && IN_HOURS=1 || IN_HOURS=0
else
  (( START_MIN >= HOURS_START || START_MIN < HOURS_END )) && IN_HOURS=1 || IN_HOURS=0
fi
if [[ "$IN_HOURS" -ne 1 ]]; then
  echo "排程時間 $(printf '%02d:%02d' "$HOUR" "$MINUTE") 不在做事的時段 ${HOURS} 內；請改排程時間或加 --hours" >&2
  exit 2
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "正在編譯 loreshelf-cli（release）..."
  cargo build --release --manifest-path "$REPO_DIR/L-Shelf/Cargo.toml" -p loreshelf-cli
  mkdir -p "$(dirname "$BIN")"
  cp "$BUILT" "$BIN.new" && mv "$BIN.new" "$BIN"
elif [[ ! -x "$BIN" ]]; then
  echo "還沒有安裝過執行檔（${BIN}），不能用 --skip-build；請拿掉它再裝一次。" >&2
  exit 1
fi

mkdir -p "$HOME/Library/LaunchAgents" "$LOG_DIR"

BIN_XML="$(xml_escape "$BIN")"
REPO_XML="$(xml_escape "$REPO_DIR")"
LOG_XML="$(xml_escape "$LOG_FILE")"

if [[ "$MODE" == "weekly" ]]; then
  CALENDAR_XML="    <key>Weekday</key>
    <integer>${WEEKDAY}</integer>
    <key>Hour</key>
    <integer>${HOUR}</integer>
    <key>Minute</key>
    <integer>${MINUTE}</integer>"
  SCHEDULE_DESC="$(printf '每%s %02d:%02d' "$(weekday_label "$WEEKDAY")" "$HOUR" "$MINUTE")"
else
  CALENDAR_XML="    <key>Hour</key>
    <integer>${HOUR}</integer>
    <key>Minute</key>
    <integer>${MINUTE}</integer>"
  SCHEDULE_DESC="$(printf '每日 %02d:%02d' "$HOUR" "$MINUTE")"
fi

cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>${LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>${BIN_XML}</string>
    <string>auto</string>
    <string>--ac-only</string>
    <string>--idle-mins</string>
    <string>${IDLE_MINS}</string>
    <string>--local-only</string>
    <string>--notify</string>
    <string>--hours</string>
    <string>${HOURS}</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${REPO_XML}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
  </dict>
  <key>StartCalendarInterval</key>
  <dict>
${CALENDAR_XML}
  </dict>
  <key>ProcessType</key>
  <string>Background</string>
  <key>LowPriorityIO</key>
  <true/>
  <key>StandardOutPath</key>
  <string>${LOG_XML}</string>
  <key>StandardErrorPath</key>
  <string>${LOG_XML}</string>
</dict>
</plist>
EOF

launchctl bootout "gui/$UID_NUM" "$PLIST" 2>/dev/null || true
launchctl bootstrap "gui/$UID_NUM" "$PLIST"

cat <<EOF

✔ 已安裝並載入 L-Shelf 離峰自動整理排程
  排程時間：${SCHEDULE_DESC}（僅插電、閒置滿 ${IDLE_MINS} 分鐘、純本機模型）
  做事時段：${HOURS}（時間一到就停；時段外不做）
  設定檔：  ${PLIST}
  執行檔：  ${BIN}

請完成以下 macOS 設定，確保半夜自動整理能順利執行：

1. 授予完全磁碟取用權限（讀取 Downloads / Desktop / Documents 所需）：
   系統設定 → 隱私權與安全性 → 完全磁碟取用權限 → 按「＋」加入：
   ${BIN}

2. 闔蓋接外接螢幕／插電防睡眠設定（避免排程時段進入深度睡眠）：
   執行：sudo pmset -c sleep 0
   或前往「系統設定 → 電池 → 選項」，開啟「使用電源轉接器時，顯示器關閉時防止自動進入睡眠」。

3. 手動測試與紀錄位置：
   手動立即試跑（不檢查閒置；${HOURS} 以外不做事）：
     "${BIN}" auto --local-only --notify --hours ${HOURS}
   透過 launchd 立即觸發：
     launchctl kickstart -k "gui/${UID_NUM}/${LABEL}"
   查看排程狀態與紀錄：
     "${REPO_DIR}/scripts/install-shelf-schedule.sh" --status
   紀錄檔位置：
     ${LOG_FILE}
EOF
