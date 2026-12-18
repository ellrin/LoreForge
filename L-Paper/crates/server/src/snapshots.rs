//! Version snapshots for visual diffing (`#9 版本快照與視覺化差異比對`).
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET  | /api/papers/{name}/snapshots      | list saved snapshots (newest first) + `.papercomposer/original` if present |
//! | POST | /api/papers/{name}/snapshots      | save an atomic snapshot of current sections into `.papercomposer/snapshots/<id>.json` |
//! | GET  | /api/papers/{name}/snapshots/{id} | read a snapshot's sections for side-by-side / inline diffing |

use crate::{bad, paper_dir, Shared};
use axum::{
    extract::{Path as AxPath, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use pc_core::paper::{self, Section};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SNAPSHOTS_DIR: &str = "snapshots";
pub const ORIGINAL_ID: &str = "original";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotSummary {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub sections_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotData {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub sections: Vec<Section>,
}

#[derive(Debug, Deserialize, Default)]
pub struct CreateSnapshotBody {
    #[serde(default)]
    pub label: String,
}

pub(crate) fn router(_state: Shared) -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/snapshots", get(list_snapshots).post(create_snapshot))
        .route("/api/papers/{name}/snapshots/{id}", get(get_snapshot))
}

/// Accept only safe snapshot IDs: ASCII alphanumerics, `-`, `_` (no path separators or `..`).
pub fn safe_snapshot_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn snapshots_dir(paper: &Path) -> PathBuf {
    paper::app_dir(paper).join(SNAPSHOTS_DIR)
}

fn original_dir(paper: &Path) -> PathBuf {
    paper::app_dir(paper).join(ORIGINAL_ID)
}

fn unique_snapshot_id(dir: &Path) -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let base = format!("snap-{ms}");
    if !dir.join(format!("{base}.json")).exists() {
        return base;
    }
    for k in 1u32..1000 {
        let candidate = format!("{base}-{k}");
        if !dir.join(format!("{candidate}.json")).exists() {
            return candidate;
        }
    }
    format!("{base}-x")
}

/// Load sections from `<paper>/.papercomposer/original/` if it exists and holds `.tex` files.
fn load_original_sections(paper: &Path) -> Option<Vec<Section>> {
    let orig = original_dir(paper);
    if !orig.is_dir() {
        return None;
    }
    if orig.join("main.tex").is_file() || orig.join("sections").is_dir() {
        let secs = pc_core::open::sections(&orig);
        if !secs.is_empty() {
            return Some(secs);
        }
    }
    // Fallback: flat `.tex` files directly inside `.papercomposer/original/`
    let mut files: Vec<PathBuf> = std::fs::read_dir(&orig)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "tex"))
        .collect();
    files.sort();
    let mut secs = Vec::new();
    for f in files {
        let fname = f.file_name().and_then(|n| n.to_str()).unwrap_or("section.tex");
        if fname == "main.tex" {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&f) {
            secs.push(paper::parse_section(fname, &text));
        }
    }
    if secs.is_empty() { None } else { Some(secs) }
}

pub fn list_snapshots_in(paper: &Path) -> Vec<SnapshotSummary> {
    let dir = snapshots_dir(paper);
    let mut items: Vec<SnapshotSummary> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&p) else { continue };
            let Ok(data) = serde_json::from_str::<SnapshotData>(&raw) else { continue };
            items.push(SnapshotSummary {
                id: data.id,
                label: data.label,
                created_at: data.created_at,
                sections_count: data.sections.len(),
            });
        }
    }
    // Newest first (ISO-8601 string + snapshot id descending)
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));

    if let Some(orig_secs) = load_original_sections(paper) {
        items.push(SnapshotSummary {
            id: ORIGINAL_ID.to_string(),
            label: "原始備份（original）".to_string(),
            created_at: String::new(),
            sections_count: orig_secs.len(),
        });
    }
    items
}

pub fn create_snapshot_in(paper: &Path, label: &str) -> Result<SnapshotSummary, String> {
    let dir = snapshots_dir(paper);
    std::fs::create_dir_all(&dir).map_err(|e| format!("建立快照資料夾失敗：{e}"))?;
    let sections = pc_core::open::sections(paper);
    let id = unique_snapshot_id(&dir);
    let created_at = pc_core::review::now();
    let trimmed = label.trim();
    let final_label = if trimmed.is_empty() {
        "手動快照".to_string()
    } else {
        trimmed.chars().take(120).collect()
    };
    let data = SnapshotData {
        id: id.clone(),
        label: final_label.clone(),
        created_at: created_at.clone(),
        sections,
    };
    let json = serde_json::to_string_pretty(&data).map_err(|e| format!("序列化快照失敗：{e}"))?;
    let dest = dir.join(format!("{id}.json"));
    paper::write_atomic(&dest, &json).map_err(|e| format!("寫入快照失敗：{e}"))?;
    Ok(SnapshotSummary {
        id,
        label: final_label,
        created_at,
        sections_count: data.sections.len(),
    })
}

pub fn get_snapshot_in(paper: &Path, id: &str) -> Result<SnapshotData, (StatusCode, String)> {
    if !safe_snapshot_id(id) {
        return Err((StatusCode::BAD_REQUEST, "無效的快照編號".to_string()));
    }
    if id == ORIGINAL_ID {
        let Some(sections) = load_original_sections(paper) else {
            return Err((StatusCode::NOT_FOUND, "找不到原始備份（original）".to_string()));
        };
        return Ok(SnapshotData {
            id: ORIGINAL_ID.to_string(),
            label: "原始備份（original）".to_string(),
            created_at: String::new(),
            sections,
        });
    }
    let path = snapshots_dir(paper).join(format!("{id}.json"));
    if !path.is_file() {
        return Err((StatusCode::NOT_FOUND, format!("找不到快照 {id}")));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("讀取快照失敗：{e}")))?;
    serde_json::from_str::<SnapshotData>(&raw).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("快照格式損毀：{e}")))
}

async fn list_snapshots(State(s): State<Shared>, AxPath(name): AxPath<String>) -> axum::response::Response {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    Json(list_snapshots_in(&dir)).into_response()
}

async fn create_snapshot(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    body: Option<Json<CreateSnapshotBody>>,
) -> axum::response::Response {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let label = body.map(|b| b.0.label).unwrap_or_default();
    match create_snapshot_in(&dir, &label) {
        Ok(summary) => (StatusCode::CREATED, Json(summary)).into_response(),
        Err(e) => bad(&e),
    }
}

async fn get_snapshot(
    State(s): State<Shared>,
    AxPath((name, id)): AxPath<(String, String)>,
) -> axum::response::Response {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    match get_snapshot_in(&dir, &id) {
        Ok(data) => Json(data).into_response(),
        Err((code, msg)) => (code, msg).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_paper() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        std::fs::create_dir_all(root.join("sections")).unwrap();
        std::fs::write(
            root.join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\input{sections/01-intro}\n\\input{sections/02-method}\n\\end{document}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("sections/01-intro.tex"),
            "\\section{Introduction}\nFirst paragraph of intro.\n\nSecond paragraph of intro.\n",
        )
        .unwrap();
        std::fs::write(
            root.join("sections/02-method.tex"),
            "\\section{Method}\nOur method uses $x + y$.\n",
        )
        .unwrap();
        tmp
    }

    #[test]
    fn snapshot_crud_and_ordering() {
        let tmp = make_temp_paper();
        let root = tmp.path();

        assert!(list_snapshots_in(root).is_empty());

        let first = create_snapshot_in(root, "初稿 v1").unwrap();
        assert_eq!(first.label, "初稿 v1");
        assert_eq!(first.sections_count, 2);

        // Edit a section and save a second snapshot
        std::fs::write(
            root.join("sections/01-intro.tex"),
            "\\section{Introduction}\nRevised first paragraph.\n\nSecond paragraph of intro.\n",
        )
        .unwrap();
        let second = create_snapshot_in(root, "").unwrap();
        assert_eq!(second.label, "手動快照");
        assert_ne!(first.id, second.id);

        let list = list_snapshots_in(root);
        assert_eq!(list.len(), 2);
        // Newest first
        assert_eq!(list[0].id, second.id);
        assert_eq!(list[1].id, first.id);

        // Reading first snapshot still has the original unedited paragraph
        let loaded_first = get_snapshot_in(root, &first.id).unwrap();
        assert_eq!(loaded_first.sections.len(), 2);
        assert!(loaded_first.sections[0].paragraphs[0].contains("First paragraph"));

        let loaded_second = get_snapshot_in(root, &second.id).unwrap();
        assert!(loaded_second.sections[0].paragraphs[0].contains("Revised first paragraph"));
    }

    #[test]
    fn original_backup_is_listed_and_readable() {
        let tmp = make_temp_paper();
        let root = tmp.path();

        let orig_sec = paper::app_dir(root).join("original").join("sections");
        std::fs::create_dir_all(&orig_sec).unwrap();
        std::fs::write(
            paper::app_dir(root).join("original").join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\input{sections/01-intro}\n\\end{document}\n",
        )
        .unwrap();
        std::fs::write(
            orig_sec.join("01-intro.tex"),
            "\\section{Introduction}\nOriginal archived intro.\n",
        )
        .unwrap();

        let list = list_snapshots_in(root);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, ORIGINAL_ID);
        assert_eq!(list[0].sections_count, 1);

        let data = get_snapshot_in(root, ORIGINAL_ID).unwrap();
        assert_eq!(data.sections.len(), 1);
        assert!(data.sections[0].paragraphs[0].contains("Original archived intro."));
    }

    #[test]
    fn rejects_unsafe_snapshot_ids() {
        let tmp = make_temp_paper();
        let root = tmp.path();

        assert!(!safe_snapshot_id(""));
        assert!(!safe_snapshot_id("../secret"));
        assert!(!safe_snapshot_id("a/b"));
        assert!(!safe_snapshot_id("snap.json"));
        assert!(safe_snapshot_id("snap-1700000000000"));

        let err = get_snapshot_in(root, "../main").unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);

        let missing = get_snapshot_in(root, "snap-nonexistent").unwrap_err();
        assert_eq!(missing.0, StatusCode::NOT_FOUND);
    }
}
