#!/usr/bin/env sh
# Local read-only real-scale smoke check for LoreForge private workspaces.
# Safe for public repos & CI: skips cleanly (exit 0) if private/ does not exist,
# never writes to private/, and prints counts/percentages/statuses only.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(dirname -- "$SCRIPT_DIR")
PRIVATE_DIR="$REPO_ROOT/private"

if [ ! -d "$PRIVATE_DIR" ]; then
    printf '%s\n' "check-real-scale: no private/ directory at repo root (public/CI mode) — skipping."
    exit 0
fi

if ! command -v python3 >/dev/null 2>&1; then
    printf '%s\n' "check-real-scale: python3 is required to run real-scale checks." >&2
    exit 1
fi

TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/loreforge-scale-check.XXXXXX")
cleanup() {
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

PRIVATE_DIR="$PRIVATE_DIR" python3 - <<'PY'
import csv
import json
import os
from collections import defaultdict
from pathlib import Path

private = Path(os.environ["PRIVATE_DIR"])
hub = private / "KnowledgeBase" / "hub"

STYLE_MAX_CHARS = 24_000
NOTES_GUIDE_MAX = 1_500
FLOW_MAX_KINDS = 28
FLOW_MAX_CHARS = 8_000
SLIDE_STANDARD_ROLES = 13

rows = []  # (area, check, status, detail)


def add(area: str, check: str, status: str, detail: str) -> None:
    rows.append((area, check, status, detail))


def pct(num: int, den: int) -> str:
    if den <= 0:
        return "0.0%"
    return f"{(num * 100.0) / den:.1f}%"


def count_subdirs(path: Path) -> int:
    if not path.is_dir():
        return 0
    return sum(1 for p in path.iterdir() if p.is_dir() and not p.name.startswith("."))


def read_json_ro(path: Path):
    try:
        with path.open("r", encoding="utf-8") as fh:
            return json.load(fh)
    except Exception:
        return None


# ── 1. L-Paper ────────────────────────────────────────────────────────────────
pc_dir = private / "PaperComposer"
phrases_csv = pc_dir / "profile" / "phrases.csv"
phrase_total = 0
transition_rows = 0
if phrases_csv.is_file():
    with phrases_csv.open("r", encoding="utf-8", newline="") as fh:
        reader = csv.DictReader(fh)
        for row in reader:
            phrase_total += 1
            pos = (row.get("position") or "").strip().lower()
            if pos == "transition":
                transition_rows += 1
    add(
        "L-Paper",
        "phrases.csv transitions",
        "PASS" if transition_rows > 0 else "WARN",
        f"transitions={transition_rows}/{phrase_total} ({pct(transition_rows, phrase_total)})",
    )
else:
    add("L-Paper", "phrases.csv transitions", "WARN", "file missing")

pc_pat_meta = hub / "meta" / "pc.patterns"
pat_meta_files = sorted(pc_pat_meta.glob("*.json")) if pc_pat_meta.is_dir() else []
pat_tagged = 0
for mf in pat_meta_files:
    data = read_json_ro(mf)
    if isinstance(data, dict):
        tags = data.get("tags")
        if isinstance(tags, dict) and any(bool(v) for v in tags.values()):
            pat_tagged += 1
denom_pat = max(phrase_total, len(pat_meta_files))
add(
    "L-Paper",
    "pc.patterns tag coverage",
    "PASS" if pat_tagged > 0 else "WARN",
    f"tagged={pat_tagged}/{denom_pat} ({pct(pat_tagged, denom_pat)}; meta_files={len(pat_meta_files)})",
)

style_dir = pc_dir / "style"
style_files = sorted(style_dir.glob("*.md")) if style_dir.is_dir() else []
style_chars = 0
for sf in style_files:
    try:
        style_chars += len(sf.read_text(encoding="utf-8"))
    except Exception:
        pass
add(
    "L-Paper",
    "style/*.md budget",
    "PASS" if style_chars <= STYLE_MAX_CHARS else "WARN",
    f"files={len(style_files)}, chars={style_chars}/{STYLE_MAX_CHARS} ({pct(style_chars, STYLE_MAX_CHARS)})",
)

pub_count = count_subdirs(pc_dir / "publishers")
venue_count = count_subdirs(pc_dir / "venues")
add(
    "L-Paper",
    "publishers & venues",
    "PASS" if (pub_count > 0 or venue_count > 0) else "WARN",
    f"publishers={pub_count}, venues={venue_count}",
)

# ── 2. L-Slide ────────────────────────────────────────────────────────────────
sc_dir = private / "SlideComposer"
voice_examples = sc_dir / "voice" / "examples.json"
if voice_examples.is_file():
    vdata = read_json_ro(voice_examples)
    if isinstance(vdata, dict):
        v_roles = vdata.get("roles") if isinstance(vdata.get("roles"), dict) else {}
        populated_roles = 0
        total_lines = 0
        for rval in v_roles.values():
            if isinstance(rval, dict):
                n = (
                    len(rval.get("titles") or [])
                    + len(rval.get("bullets") or [])
                    + len(rval.get("captions") or [])
                )
                total_lines += n
                if n > 0:
                    populated_roles += 1
        decks = vdata.get("decks", 0)
        add(
            "L-Slide",
            "voice/examples.json roles",
            "PASS" if populated_roles > 0 else "WARN",
            f"populated_roles={populated_roles}/{SLIDE_STANDARD_ROLES} ({pct(populated_roles, SLIDE_STANDARD_ROLES)}), lines={total_lines}, decks={decks}",
        )
    else:
        add("L-Slide", "voice/examples.json roles", "WARN", "invalid json")
else:
    add("L-Slide", "voice/examples.json roles", "WARN", "file missing")

notes_md = sc_dir / "voice" / "notes.md"
if notes_md.is_file():
    notes_chars = len(notes_md.read_text(encoding="utf-8"))
    add(
        "L-Slide",
        "voice/notes.md budget",
        "PASS" if notes_chars <= NOTES_GUIDE_MAX else "WARN",
        f"chars={notes_chars}/{NOTES_GUIDE_MAX} ({pct(notes_chars, NOTES_GUIDE_MAX)})",
    )
else:
    add("L-Slide", "voice/notes.md budget", "WARN", "file missing")

# ── 3. lore-flow ──────────────────────────────────────────────────────────────
def scan_flow_modules(flow_root: Path):
    mod_dir = flow_root / "modules"
    file_count = 0
    kinds = set()
    est_chars = 0
    if not mod_dir.is_dir():
        return file_count, kinds, est_chars
    for entry in sorted(mod_dir.iterdir()):
        if entry.is_dir() and not entry.name.startswith("."):
            folder_kind = entry.name
            for jf in sorted(entry.glob("*.json")):
                file_count += 1
                data = read_json_ro(jf)
                kind = folder_kind
                if isinstance(data, dict) and isinstance(data.get("kind"), str) and data["kind"].strip():
                    kind = data["kind"].strip()
                kinds.add(kind)
                desc = data.get("description", "") if isinstance(data, dict) else ""
                est_chars += len(kind) + len(jf.stem) + len(str(desc)) + 24
        elif entry.is_file() and entry.suffix == ".json":
            file_count += 1
            data = read_json_ro(entry)
            if isinstance(data, dict) and isinstance(data.get("kind"), str) and data["kind"].strip():
                kind = data["kind"].strip()
                kinds.add(kind)
                desc = data.get("description", "")
                est_chars += len(kind) + len(str(desc)) + 24
    return file_count, kinds, est_chars


shared_files, shared_kinds, shared_chars = scan_flow_modules(private / "shared" / "flow")
sc_files, sc_kinds, sc_chars = scan_flow_modules(sc_dir / "flow")
all_kinds = shared_kinds | sc_kinds
total_mod_files = shared_files + sc_files
total_est_chars = shared_chars + sc_chars

add(
    "lore-flow",
    "custom modules (shared+sc)",
    "PASS" if total_mod_files > 0 else "WARN",
    f"files={total_mod_files} (shared={shared_files}, sc={sc_files}), unique_kinds={len(all_kinds)}",
)

# Detect twin kind names (e.g. a-b vs b-a: same hyphen-split tokens in different order)
token_groups = defaultdict(list)
for k in sorted(all_kinds):
    parts = [p for p in k.lower().replace("_", "-").split("-") if p]
    if len(parts) >= 2:
        token_groups[tuple(sorted(parts))].append(k)
twin_groups = sum(1 for ks in token_groups.values() if len(ks) > 1)
add(
    "lore-flow",
    "duplicate twin kind names",
    "PASS" if twin_groups == 0 else "WARN",
    f"twin_groups={twin_groups}",
)

flowspecs_dir = hub / "items" / "sc.flowspecs"
flowspecs_count = len(list(flowspecs_dir.glob("*.json"))) if flowspecs_dir.is_dir() else 0
add(
    "lore-flow",
    "sc.flowspecs count",
    "PASS" if flowspecs_count > 0 else "WARN",
    f"specs={flowspecs_count}",
)

exceeds_cap = len(all_kinds) > FLOW_MAX_KINDS or total_est_chars > FLOW_MAX_CHARS
add(
    "lore-flow",
    "Top-K prompt cap check",
    "WARN" if exceeds_cap else "PASS",
    f"kinds={len(all_kinds)}/{FLOW_MAX_KINDS}, est_chars={total_est_chars}/{FLOW_MAX_CHARS}"
    + (" (Top-K cap active)" if exceeds_cap else ""),
)

# ── 4. L-Brain ────────────────────────────────────────────────────────────────
kb_nodes_dir = private / "KnowledgeBase" / "nodes"
card_count = sum(1 for _ in kb_nodes_dir.rglob("*.json")) if kb_nodes_dir.is_dir() else 0
add(
    "L-Brain",
    "knowledge cards",
    "PASS" if card_count > 0 else "WARN",
    f"cards={card_count}",
)

meta_root = hub / "meta"
items_root = hub / "items"
meta_files = list(meta_root.rglob("*.json")) if meta_root.is_dir() else []
item_files = list(items_root.rglob("*.json")) if items_root.is_dir() else []

used_meta = 0
for mf in meta_files:
    data = read_json_ro(mf)
    if isinstance(data, dict) and int(data.get("used") or 0) > 0:
        used_meta += 1

used_items = 0
for itf in item_files:
    data = read_json_ro(itf)
    if isinstance(data, dict) and int(data.get("used") or 0) > 0:
        used_items += 1

total_tracked = len(meta_files) + len(item_files)
total_used = used_meta + used_items

add(
    "L-Brain",
    "hub meta & items",
    "PASS" if total_tracked > 0 else "WARN",
    f"meta={len(meta_files)}, items={len(item_files)}",
)

usage_log = hub / "usage.jsonl"
usage_lines = 0
if usage_log.is_file():
    with usage_log.open("r", encoding="utf-8") as fh:
        usage_lines = sum(1 for line in fh if line.strip())

add(
    "L-Brain",
    "usage feedback (used > 0)",
    "PASS" if total_used > 0 else "WARN",
    f"used>0={total_used}/{total_tracked} ({pct(total_used, total_tracked)}; meta={used_meta}, items={used_items}, log_lines={usage_lines})",
)

# ── Print concise summary table (counts & percentages only) ──────────────────
print("Real-Scale Read-Only Smoke Check")
print("=" * 88)
print(f"{'AREA':<10} {'CHECK':<28} {'STATUS':<6} DETAIL")
print("-" * 88)
pass_n = 0
warn_n = 0
for area, check, status, detail in rows:
    if status == "PASS":
        pass_n += 1
    else:
        warn_n += 1
    print(f"{area:<10} {check:<28} {status:<6} {detail}")
print("-" * 88)
print(f"Summary: {pass_n} PASS, {warn_n} WARN (read-only; private/ untouched)")
PY
