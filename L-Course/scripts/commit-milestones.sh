#!/bin/sh
# L-Course 後端小步分批 Commit 腳本（嚴格隔離 Astra 6.3 檔案與其他 App 既有未提交修改）
# 執行前確認：
#   - 絕對不 stage L-Course/l-course-master-plan.html、L-Course/docs/art/**、L-Course/web/**
#   - 絕對不 stage 其他 App 原本工作區內的既有異動
# 用法：回到工作區根目錄後逐段執行，或直接 sh L-Course/scripts/commit-milestones.sh
set -eu

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

echo "=== Commit 1/6: L-Course 基礎設定、數位學院圖示、種子資料與衛生腳本 ==="
git add L-Course/CLAUDE.md L-Course/Cargo.toml L-Course/Cargo.lock L-Course/apps/desktop/icons L-Course/scripts/hygiene-check.sh L-Course/scripts/commit-milestones.sh private-example/LoreCourse
git commit -m "L-Course: scaffold workspace, digital academy icon, starter seed and hygiene check"

echo "=== Commit 2/6: 前後端凍結契約與 HANDOFF ==="
git add L-Course/contracts L-Course/HANDOFF.md
git commit -m "L-Course: add frozen frontend/backend contracts, fixtures and HANDOFF"

echo "=== Commit 3/6: KubeRay 24 關與空白模板課程包移植 ==="
git add L-Course/packs
git commit -m "L-Course: port K8s (14), KubeRay (10) and template course packs"

echo "=== Commit 4/6: crs-core 核心引擎（狀態機、12 門禁、LEAM、地端對話、RAG、演進、橋接） ==="
git add L-Course/crates/crs-core L-Course/crates/crs-cli
git commit -m "L-Course: implement crs-core engine, 12-gate DAG, LEAM, dialogue, RAG and Lore bridges"

echo "=== Commit 5/6: crs-server (--mock / live) 與 5 條 E2E 數值守恆對帳測試 ==="
git add L-Course/crates/crs-server
git commit -m "L-Course: implement crs-server local API/SSE, mock mode and 5 E2E conservation tests"

echo "=== Commit 6/6: commons 擴充（lore-engines lore-crs://、lore-research 2026 API）與 L-Deck Widget ==="
git add commons/crates/lore-engines/src/lib.rs commons/crates/lore-research L-Deck/desktop/widgets/course.js
git commit -m "commons & L-Deck: allow lore-crs://, upgrade lore-research 2026 APIs, add course widget"

echo "全部 6 筆小步 Commit 完成！請檢查 git log -6 後執行 git push。"
