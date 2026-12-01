//! Vault metadata index (`.lore-vault/index.json`) and undoable move log (`.lore-vault/moves.jsonl`).

use crate::config::canonical_or_lexical;
use crate::{Format, Result, VaultError, META_DIR};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Atomically write `data` to `path` via a sibling `.tmp.<pid>.<nanos>` file + rename.
pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{base}.tmp.{pid}.{nanos}.{seq}"));

    if let Err(e) = std::fs::write(&tmp_path, data) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    Ok(())
}

/// Normalize a relative or absolute path inside `root` into a forward-slash relative path string.
pub(crate) fn to_rel_path(root: &Path, path: &Path) -> Option<String> {
    let rel_buf: PathBuf = if path.is_relative() {
        path.to_path_buf()
    } else if let Ok(stripped) = path.strip_prefix(root) {
        stripped.to_path_buf()
    } else {
        let norm_root = canonical_or_lexical(root);
        let norm_path = canonical_or_lexical(path);
        norm_path.strip_prefix(&norm_root).ok()?.to_path_buf()
    };

    let mut parts = Vec::new();
    for comp in rel_buf.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn normalize_rel_str(raw: &str) -> String {
    raw.replace('\\', "/")
        .trim_start_matches("./")
        .trim_matches('/')
        .to_string()
}

/// One tracked document inside (or filed into) the Lore vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultEntry {
    /// Stable unique id (e.g. `v_<timestamp>_<short>`).
    pub id: String,
    /// Relative path inside the vault root using forward slashes (`L1/L2/L3/name.ext`).
    pub rel_path: String,
    pub format: Format,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub l1: String,
    #[serde(default)]
    pub l2: String,
    #[serde(default)]
    pub l3: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// When true, automatic re-organization will not move this document.
    #[serde(default)]
    pub pinned: bool,
    /// Milliseconds since epoch when created.
    #[serde(default)]
    pub created_ms: u64,
    /// Milliseconds since epoch when last updated.
    #[serde(default)]
    pub updated_ms: u64,
    /// Optional content hash (sha256 hex) for deduplication / L-Shelf interop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// `.lore-vault/index.json`: central metadata index readable by L-Paper, L-Slide, and L-Shelf.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultIndex {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<VaultEntry>,
}

impl Default for VaultIndex {
    fn default() -> Self {
        Self {
            version: default_version(),
            entries: Vec::new(),
        }
    }
}

fn default_version() -> u32 {
    1
}

fn index_path(root: &Path) -> PathBuf {
    root.join(META_DIR).join("index.json")
}

fn moves_path(root: &Path) -> PathBuf {
    root.join(META_DIR).join("moves.jsonl")
}

impl VaultIndex {
    pub fn load(root: &Path) -> Self {
        let path = index_path(root);
        match std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<VaultIndex>(&raw).ok())
        {
            Some(mut idx) => {
                if idx.version == 0 {
                    idx.version = default_version();
                }
                idx
            }
            None => Self::default(),
        }
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| VaultError::Format(format!("序列化 index.json 失敗：{e}")))?;
        atomic_write(&index_path(root), &bytes)
    }

    /// Find entry by relative path (normalized forward slashes) or absolute path inside `root`.
    pub fn find_by_path(&self, root: &Path, path: &Path) -> Option<&VaultEntry> {
        let rel = to_rel_path(root, path)?;
        self.entries
            .iter()
            .find(|e| normalize_rel_str(&e.rel_path) == rel)
    }

    pub fn find_by_id(&self, id: &str) -> Option<&VaultEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Insert or update an entry (matches by `id` or `rel_path`).
    pub fn upsert(&mut self, mut entry: VaultEntry) {
        entry.rel_path = normalize_rel_str(&entry.rel_path);
        let match_idx = self
            .entries
            .iter()
            .position(|e| e.id == entry.id)
            .or_else(|| {
                self.entries
                    .iter()
                    .position(|e| normalize_rel_str(&e.rel_path) == entry.rel_path)
            });

        if let Some(idx) = match_idx {
            let new_id = entry.id.clone();
            let new_rel = entry.rel_path.clone();
            self.entries[idx] = entry;
            // Drop any other stale duplicate matching either the id or rel_path.
            let mut i = 0;
            while i < self.entries.len() {
                if i != idx
                    && (self.entries[i].id == new_id
                        || normalize_rel_str(&self.entries[i].rel_path) == new_rel)
                {
                    self.entries.remove(i);
                } else {
                    i += 1;
                }
            }
        } else {
            self.entries.push(entry);
        }
    }

    /// Remove an entry by id or path; returns true if removed.
    pub fn remove_by_path(&mut self, root: &Path, path: &Path) -> bool {
        let rel = to_rel_path(root, path);
        let raw = path.to_string_lossy();
        let before = self.entries.len();
        self.entries.retain(|e| {
            let rel_match = rel
                .as_deref()
                .map(|r| normalize_rel_str(&e.rel_path) == r)
                .unwrap_or(false);
            let id_match = e.id == raw;
            !(rel_match || id_match)
        });
        self.entries.len() != before
    }

    /// Collect all distinct tags across the index sorted by descending frequency.
    pub fn known_tags(&self, limit: usize) -> Vec<String> {
        if limit == 0 {
            return Vec::new();
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        for entry in &self.entries {
            for tag in &entry.tags {
                let t = tag.trim();
                if !t.is_empty() {
                    *counts.entry(t.to_string()).or_insert(0) += 1;
                }
            }
        }
        let mut items: Vec<(String, usize)> = counts.into_iter().collect();
        items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        items.into_iter().take(limit).map(|(t, _)| t).collect()
    }
}

/// One recorded move/filing operation in `.lore-vault/moves.jsonl` for one-click undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveRecord {
    pub move_id: String,
    pub entry_id: String,
    pub format: Format,
    /// Absolute source path before the move.
    pub from: PathBuf,
    /// Absolute destination path after the move.
    pub to: PathBuf,
    /// Directories that did not exist before this move and were newly created (deepest-last).
    #[serde(default)]
    pub created_dirs: Vec<PathBuf>,
    /// Previous `VaultEntry` snapshot before the move (for full undo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_entry: Option<VaultEntry>,
    pub timestamp_ms: u64,
    #[serde(default)]
    pub undone: bool,
}

/// Append a `MoveRecord` line to `.lore-vault/moves.jsonl`.
pub fn append_move(root: &Path, rec: &MoveRecord) -> Result<()> {
    let path = moves_path(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let line = serde_json::to_string(rec)
        .map_err(|e| VaultError::Format(format!("序列化 MoveRecord 失敗：{e}")))?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    writeln!(file, "{line}")?;
    Ok(())
}

/// Read all move records from `.lore-vault/moves.jsonl` (oldest first).
pub fn read_moves(root: &Path) -> Vec<MoveRecord> {
    let path = moves_path(root);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<MoveRecord>(l).ok())
        .collect()
}

/// Mark a move record as undone in `.lore-vault/moves.jsonl`.
pub fn mark_move_undone(root: &Path, move_id: &str) -> Result<()> {
    let mut moves = read_moves(root);
    let mut found = false;
    for rec in &mut moves {
        if rec.move_id == move_id {
            rec.undone = true;
            found = true;
            break;
        }
    }
    if !found {
        return Err(VaultError::MoveNotFound(move_id.to_string()));
    }
    let mut buf = String::new();
    for rec in &moves {
        let line = serde_json::to_string(rec)
            .map_err(|e| VaultError::Format(format!("序列化 MoveRecord 失敗：{e}")))?;
        buf.push_str(&line);
        buf.push('\n');
    }
    atomic_write(&moves_path(root), buf.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(id: &str, rel_path: &str, tags: &[&str]) -> VaultEntry {
        VaultEntry {
            id: id.into(),
            rel_path: rel_path.into(),
            format: Format::Txt,
            title: "標題".into(),
            l1: "論文".into(),
            l2: "AI".into(),
            l3: "語言模型".into(),
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            pinned: false,
            created_ms: 1000,
            updated_ms: 1000,
            sha256: None,
        }
    }

    #[test]
    fn index_load_save_crud_and_known_tags() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Missing file -> empty default with version 1
        let mut idx = VaultIndex::load(root);
        assert_eq!(idx.version, 1);
        assert!(idx.entries.is_empty());

        idx.upsert(sample_entry(
            "v_1",
            "論文/AI/語言模型/a.txt",
            &["LLM", "推理", "安全"],
        ));
        idx.upsert(sample_entry(
            "v_2",
            "論文/AI/語言模型/b.txt",
            &["LLM", "安全", "基準"],
        ));
        idx.upsert(sample_entry(
            "v_3",
            "論文/AI/語言模型/c.txt",
            &["LLM"],
        ));
        idx.save(root).unwrap();

        let mut loaded = VaultIndex::load(root);
        assert_eq!(loaded.entries.len(), 3);
        assert_eq!(loaded.find_by_id("v_2").unwrap().rel_path, "論文/AI/語言模型/b.txt");

        // Find by relative and absolute path
        assert_eq!(
            loaded
                .find_by_path(root, Path::new("論文/AI/語言模型/a.txt"))
                .unwrap()
                .id,
            "v_1"
        );
        assert_eq!(
            loaded
                .find_by_path(root, &root.join("論文/AI/語言模型/b.txt"))
                .unwrap()
                .id,
            "v_2"
        );

        // Known tags: LLM (3), 安全 (2), 基準 (1) vs 推理 (1) alphabetical tie-break
        assert_eq!(loaded.known_tags(10), vec!["LLM", "安全", "基準", "推理"]);
        assert_eq!(loaded.known_tags(2), vec!["LLM", "安全"]);

        // Upsert updates existing by id even when rel_path changes
        let mut updated = loaded.find_by_id("v_1").unwrap().clone();
        updated.rel_path = "論文/AI/新主題/a.txt".into();
        loaded.upsert(updated);
        assert_eq!(loaded.entries.len(), 3);
        assert!(loaded
            .find_by_path(root, Path::new("論文/AI/語言模型/a.txt"))
            .is_none());
        assert_eq!(
            loaded
                .find_by_path(root, Path::new("論文/AI/新主題/a.txt"))
                .unwrap()
                .id,
            "v_1"
        );

        // Remove by path
        assert!(loaded.remove_by_path(root, &root.join("論文/AI/語言模型/b.txt")));
        assert!(!loaded.remove_by_path(root, &root.join("論文/AI/語言模型/b.txt")));
        assert_eq!(loaded.entries.len(), 2);
    }

    #[test]
    fn move_log_append_read_and_mark_undone() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        let m1 = MoveRecord {
            move_id: "m_1".into(),
            entry_id: "v_1".into(),
            format: Format::Word,
            from: root.join("_drafts/word/draft.docx"),
            to: root.join("論文/AI/模型/doc.docx"),
            created_dirs: vec![root.join("論文")],
            prev_entry: None,
            timestamp_ms: 100,
            undone: false,
        };
        let m2 = MoveRecord {
            move_id: "m_2".into(),
            entry_id: "v_2".into(),
            format: Format::Latex,
            from: root.join("_drafts/latex/draft-2"),
            to: root.join("論文/AI/模型/paper"),
            created_dirs: vec![],
            prev_entry: None,
            timestamp_ms: 200,
            undone: false,
        };

        append_move(root, &m1).unwrap();
        append_move(root, &m2).unwrap();

        let list = read_moves(root);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].move_id, "m_1");
        assert_eq!(list[1].move_id, "m_2");
        assert!(!list[0].undone);

        mark_move_undone(root, "m_1").unwrap();
        let after = read_moves(root);
        assert!(after[0].undone);
        assert!(!after[1].undone);

        let err = mark_move_undone(root, "m_missing").unwrap_err();
        assert!(matches!(err, VaultError::MoveNotFound(_)));
    }
}
