#!/bin/sh
# L-Course 衛生與 Leak Guard 前置檢查：杜絕測試暫存垃圾、超標大檔與 Log 海
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FAIL=0

echo "[hygiene] 檢查工作區：$ROOT"

# 1. 禁止 .sqlite / .db / .gguf / .env / .tmp-* 殘留於 L-Course/
BAD_FILES=$(find "$ROOT" \
  -path "$ROOT/target" -prune -o \
  -path "$ROOT/web/node_modules" -prune -o \
  \( -name "*.sqlite" -o -name "*.sqlite3" -o -name "*.db" -o -name "*.gguf" -o -name ".env" -o -name "*.tmp-*" \) \
  -print)

if [ -n "$BAD_FILES" ]; then
  echo "[FAIL] 偵測到不應存於工作樹的資料庫/暫存檔："
  echo "$BAD_FILES"
  FAIL=1
fi

# 2. 檢查單檔體積上限（5 MiB，符合 scripts/hooks/check-index.py）
BIG_FILES=$(find "$ROOT" \
  -path "$ROOT/target" -prune -o \
  -path "$ROOT/web/node_modules" -prune -o \
  -type f -size +5242880c -print)

if [ -n "$BIG_FILES" ]; then
  echo "[FAIL] 偵測到超過 5 MiB 的檔案："
  echo "$BIG_FILES"
  FAIL=1
fi

# 3. 檢查本機快取日誌總量（上限 50 MiB）
LOG_DIR="$HOME/Library/Caches/LoreForge/course/logs"
if [ -d "$LOG_DIR" ]; then
  LOG_KB=$(du -sk "$LOG_DIR" | awk '{print $1}')
  if [ "$LOG_KB" -gt 51200 ]; then
    echo "[WARN] 日誌目錄超過 50 MiB (${LOG_KB} KiB)，請執行輪轉清理：$LOG_DIR"
  else
    echo "[OK] 日誌容量正常：${LOG_KB} KiB / 51200 KiB"
  fi
fi

# 4. 清除 .tmp-test 殘留
if [ -d "$ROOT/.tmp-test" ]; then
  rm -rf "$ROOT/.tmp-test"
  echo "[OK] 已清除 .tmp-test 測試暫存目錄"
fi

if [ "$FAIL" -ne 0 ]; then
  echo "[hygiene] 檢查未通過，請清理後再提交。"
  exit 1
fi

echo "[hygiene] 全部通過（0 違規暫存檔、0 超標大檔）。"
