//! Filesystem operations for the Lore vault: initialization, draft staging, atomic 3-layer filing,
//! manual moves, and one-click undo.

use crate::config::{self, canonical_or_lexical};
use crate::index::{self, MoveRecord, VaultEntry, VaultIndex};
use crate::organize::OrganizePlan;
use crate::taxonomy::Taxonomy;
use crate::{Format, Result, VaultError, DRAFTS_DIR, LOCAL_ONLY_MARKER, META_DIR};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static ID_SEQ: AtomicU64 = AtomicU64::new(0);

/// Result of filing / moving a document into the vault's 3-layer folder tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplyResult {
    pub entry: VaultEntry,
    pub abs_path: PathBuf,
    pub move_record: Option<MoveRecord>,
    /// Newly created folders along `L1 / L2 / L3` (empty if all existed).
    pub created_dirs: Vec<PathBuf>,
    /// True if the file/folder was actually relocated (false if already at destination).
    pub moved: bool,
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn short_id() -> String {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as u64;
    let pid = std::process::id() as u64;
    let mixed = nanos ^ (pid.wrapping_mul(0x9E37_79B9)) ^ (seq.wrapping_mul(0x517C_C1B7));
    format!("{:06x}{:02x}", mixed & 0xFF_FFFF, seq & 0xFF)
}

/// Howard Hinnant's civil-from-days algorithm (UTC).
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

fn utc_now_parts() -> (i32, u32, u32, u32, u32, u32, u32) {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs();
    let days = (total_secs / 86_400) as i64;
    let rem = total_secs % 86_400;
    let hour = (rem / 3600) as u32;
    let min = ((rem % 3600) / 60) as u32;
    let sec = (rem % 60) as u32;
    let ms = dur.subsec_millis();
    let (year, month, day) = civil_from_days(days);
    (year, month, day, hour, min, sec, ms)
}

fn today_ymd() -> String {
    let (y, m, d, _, _, _, _) = utc_now_parts();
    format!("{y:04}-{m:02}-{d:02}")
}

fn has_date_prefix(stem: &str) -> bool {
    let b = stem.as_bytes();
    b.len() >= 11
        && b[0..4].iter().all(|c| c.is_ascii_digit())
        && b[4] == b'-'
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[7] == b'-'
        && b[8..10].iter().all(|c| c.is_ascii_digit())
        && (b[10] == b'_' || b[10] == b'-')
}

fn validate_layer_segment(label: &str, seg: &str) -> Result<String> {
    let trimmed = seg.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(VaultError::InvalidPath(format!(
            "無效的 {label} 分類名稱：{seg:?}"
        )));
    }
    Ok(trimmed.to_string())
}

fn sanitize_local_stem(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.trim().chars() {
        if ch.is_control() {
            continue;
        }
        let mapped = match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    let cleaned = out.trim_matches(|c: char| c == '.' || c == ' ' || c == '-');
    let truncated: String = cleaned.chars().take(max_chars).collect();
    truncated
        .trim_matches(|c: char| c == '.' || c == ' ' || c == '-')
        .to_string()
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    canonical_or_lexical(a) == canonical_or_lexical(b)
}

fn free_target_in_dir(
    dest_dir: &Path,
    plan_filename: &str,
    title: &str,
    src: &Path,
    format: Format,
    date_prefix: bool,
) -> PathBuf {
    let is_dir_target = format.is_package() || src.is_dir();

    let ext: Option<String> = if is_dir_target {
        None
    } else {
        src.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.trim().trim_start_matches('.').to_string())
            .filter(|e| !e.is_empty())
            .or_else(|| format.default_ext().map(String::from))
    };

    let mut stem = sanitize_local_stem(plan_filename, 80);
    if stem.is_empty() {
        stem = sanitize_local_stem(title, 80);
    }
    if stem.is_empty() {
        if let Some(s) = src.file_stem().and_then(|s| s.to_str()) {
            stem = sanitize_local_stem(s, 80);
        }
    }
    if stem.is_empty() {
        stem = "untitled".to_string();
    }

    // Strip redundant extension from stem if already present.
    if let Some(ref ext_str) = ext {
        let suffix = format!(".{ext_str}");
        if let Some(cut) = stem.len().checked_sub(suffix.len()) {
            if cut > 0
                && stem.is_char_boundary(cut)
                && stem[cut..].eq_ignore_ascii_case(&suffix)
            {
                stem.truncate(cut);
                stem = stem.trim_end_matches(['.', ' ', '-']).to_string();
                if stem.is_empty() {
                    stem = "untitled".to_string();
                }
            }
        }
    }

    let base = if date_prefix && !has_date_prefix(&stem) {
        format!("{}_{}", today_ymd(), stem)
    } else {
        stem
    };

    let make_candidate = |suffix: Option<usize>| -> PathBuf {
        let name = match (suffix, &ext) {
            (None, Some(e)) => format!("{base}.{e}"),
            (None, None) => base.clone(),
            (Some(n), Some(e)) => format!("{base}-{n}.{e}"),
            (Some(n), None) => format!("{base}-{n}"),
        };
        dest_dir.join(name)
    };

    let first = make_candidate(None);
    if paths_equal(&first, src) || !first.exists() {
        return first;
    }

    for n in 2..=10_000 {
        let cand = make_candidate(Some(n));
        if paths_equal(&cand, src) || !cand.exists() {
            return cand;
        }
    }

    dest_dir.join(match &ext {
        Some(e) => format!("{base}-{}.{e}", short_id()),
        None => format!("{base}-{}", short_id()),
    })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let child_src = entry.path();
        let child_dst = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&child_src, &child_dst)?;
        } else if ft.is_symlink() {
            let link_target = std::fs::read_link(&child_src)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(link_target, &child_dst)?;
            #[cfg(not(unix))]
            std::fs::copy(&child_src, &child_dst)?;
        } else {
            std::fs::copy(&child_src, &child_dst)?;
        }
    }
    Ok(())
}

fn move_path(src: &Path, dst: &Path) -> Result<()> {
    if let Err(rename_err) = std::fs::rename(src, dst) {
        // Fallback for cross-device / cross-mount moves: copy, verify, then remove source.
        if src.is_dir() {
            if let Err(copy_err) = copy_dir_recursive(src, dst) {
                let _ = std::fs::remove_dir_all(dst);
                return Err(VaultError::Io(std::io::Error::new(
                    copy_err.kind(),
                    format!("搬移資料夾失敗（rename: {rename_err}; copy: {copy_err}）"),
                )));
            }
            std::fs::remove_dir_all(src)?;
        } else if src.is_file() {
            let src_len = std::fs::metadata(src)?.len();
            if let Err(copy_err) = std::fs::copy(src, dst) {
                let _ = std::fs::remove_file(dst);
                return Err(VaultError::Io(std::io::Error::new(
                    copy_err.kind(),
                    format!("搬移檔案失敗（rename: {rename_err}; copy: {copy_err}）"),
                )));
            }
            let dst_len = std::fs::metadata(dst)?.len();
            if dst_len != src_len {
                let _ = std::fs::remove_file(dst);
                return Err(VaultError::Io(std::io::Error::other(format!(
                    "跨磁碟複製長度不符：來源 {src_len} bytes，目標 {dst_len} bytes"
                ))));
            }
            std::fs::remove_file(src)?;
        } else {
            return Err(rename_err.into());
        }
    }
    Ok(())
}

fn compute_sha256_file(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Some(hex)
}

fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for t in tags {
        let trimmed = t.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn make_abs(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    }
}

/// Ensure the vault root exists, passes safety validation, contains `.lore-local-only`,
/// `.lore-vault/`, `_drafts/`, and a `taxonomy.toml`.
pub fn ensure_vault(root: &Path, loreforge_root: Option<&Path>) -> Result<()> {
    config::validate_root(root, loreforge_root)?;
    std::fs::create_dir_all(root)?;
    std::fs::create_dir_all(root.join(META_DIR))?;
    std::fs::create_dir_all(root.join(DRAFTS_DIR))?;

    let marker = root.join(LOCAL_ONLY_MARKER);
    if !marker.exists() {
        std::fs::write(&marker, "Local-only Lore vault. Never sync with git.\n")?;
    }

    let tax_path = root.join(META_DIR).join("taxonomy.toml");
    if !tax_path.exists() {
        Taxonomy::default().save(root)?;
    }

    Ok(())
}

/// Allocate a fresh non-colliding path inside `<root>/_drafts/<format>/` for a new document.
/// For single-file formats (`Word`, `Txt`, `Slide`), returns a file path with extension.
/// For package formats (`Latex`), returns a new directory path.
pub fn draft_path(root: &Path, format: Format, ext_override: Option<&str>) -> Result<PathBuf> {
    let dir = root.join(DRAFTS_DIR).join(format.as_str());
    std::fs::create_dir_all(&dir)?;

    let (y, m, d, h, min, s, ms) = utc_now_parts();
    let stem = format!("draft-{y:04}{m:02}{d:02}-{h:02}{min:02}{s:02}-{ms:03}");

    let ext = if format.is_package() {
        None
    } else {
        ext_override
            .map(|e| e.trim().trim_start_matches('.'))
            .filter(|e| !e.is_empty())
            .or_else(|| format.default_ext())
    };

    let make_path = |suffix: Option<usize>| -> PathBuf {
        let name = match (suffix, ext) {
            (None, Some(e)) => format!("{stem}.{e}"),
            (None, None) => stem.clone(),
            (Some(n), Some(e)) => format!("{stem}-{n}.{e}"),
            (Some(n), None) => format!("{stem}-{n}"),
        };
        dir.join(name)
    };

    let first = make_path(None);
    if !first.exists() {
        return Ok(first);
    }

    for n in 2..=10_000 {
        let cand = make_path(Some(n));
        if !cand.exists() {
            return Ok(cand);
        }
    }

    Ok(dir.join(match ext {
        Some(e) => format!("{stem}-{}.{e}", short_id()),
        None => format!("{stem}-{}", short_id()),
    }))
}

/// Apply an `OrganizePlan` to an existing document at `src`:
/// - creates missing `L1 / L2 / L3` directories under `root` (recording which ones were created)
/// - computes a collision-free target path (with optional `YYYY-MM-DD_` prefix)
/// - atomically moves `src` to target (handles same-fs `rename` and cross-fs copy+verify+remove;
///   works for both single files and LaTeX project directories!)
/// - updates `.lore-vault/index.json` and appends a `MoveRecord` to `.lore-vault/moves.jsonl`
pub fn apply_plan(
    root: &Path,
    src: &Path,
    format: Format,
    title: &str,
    plan: &OrganizePlan,
    date_prefix: bool,
) -> Result<ApplyResult> {
    if !src.exists() {
        return Err(VaultError::NotFound(src.to_path_buf()));
    }

    let l1 = validate_layer_segment("L1", &plan.l1)?;
    let l2 = validate_layer_segment("L2", &plan.l2)?;
    let l3 = validate_layer_segment("L3", &plan.l3)?;

    let d1 = root.join(&l1);
    let d2 = d1.join(&l2);
    let d3 = d2.join(&l3);

    let mut created_dirs = Vec::new();
    for d in [&d1, &d2, &d3] {
        if !d.exists() {
            created_dirs.push(d.clone());
        }
    }
    std::fs::create_dir_all(&d3)?;

    let target = free_target_in_dir(&d3, &plan.filename, title, src, format, date_prefix);
    let already_there = paths_equal(&target, src);

    if !already_there && src.is_dir() {
        let norm_src = canonical_or_lexical(src);
        let norm_dst = canonical_or_lexical(&target);
        if norm_dst.starts_with(&norm_src) {
            for d in created_dirs.iter().rev() {
                let _ = std::fs::remove_dir(d);
            }
            return Err(VaultError::InvalidPath(format!(
                "不可將資料夾搬進自身內部：{} -> {}",
                src.display(),
                target.display()
            )));
        }
    }

    let from_abs = make_abs(src);
    let to_abs = make_abs(&target);

    if !already_there {
        if let Err(e) = move_path(src, &target) {
            for d in created_dirs.iter().rev() {
                let _ = std::fs::remove_dir(d);
            }
            return Err(e);
        }
    }

    let sha256 = compute_sha256_file(&target);
    let now_ms = current_time_ms();
    let rel_path = index::to_rel_path(root, &target)
        .ok_or_else(|| VaultError::InvalidPath(format!("無法計算相對路徑：{}", target.display())))?;

    let mut idx = VaultIndex::load(root);
    let existing = idx
        .find_by_path(root, src)
        .or_else(|| idx.find_by_path(root, &target))
        .cloned();
    let prev_entry = existing.clone();

    let entry_id = existing
        .as_ref()
        .map(|e| e.id.clone())
        .unwrap_or_else(|| format!("v_{now_ms}_{}", short_id()));
    let created_ms = existing
        .as_ref()
        .map(|e| e.created_ms)
        .filter(|&ts| ts > 0)
        .unwrap_or(now_ms);
    let pinned = existing.as_ref().map(|e| e.pinned).unwrap_or(false);
    let resolved_title = if !title.trim().is_empty() {
        title.trim().to_string()
    } else if let Some(ref ex) = existing {
        if !ex.title.trim().is_empty() {
            ex.title.clone()
        } else {
            plan.filename.trim().to_string()
        }
    } else {
        plan.filename.trim().to_string()
    };

    let entry = VaultEntry {
        id: entry_id.clone(),
        rel_path,
        format,
        title: resolved_title,
        l1,
        l2,
        l3,
        tags: clean_tags(&plan.tags),
        pinned,
        created_ms,
        updated_ms: now_ms,
        sha256,
    };

    idx.upsert(entry.clone());
    idx.save(root)?;

    if already_there {
        return Ok(ApplyResult {
            entry,
            abs_path: target,
            move_record: None,
            created_dirs,
            moved: false,
        });
    }

    let rec = MoveRecord {
        move_id: format!("m_{now_ms}_{}", short_id()),
        entry_id,
        format,
        from: from_abs,
        to: to_abs,
        created_dirs: created_dirs.clone(),
        prev_entry,
        timestamp_ms: now_ms,
        undone: false,
    };
    index::append_move(root, &rec)?;

    Ok(ApplyResult {
        entry,
        abs_path: target,
        move_record: Some(rec),
        created_dirs,
        moved: true,
    })
}

/// Update tags / pinned flag for an existing vault entry without moving the file.
pub fn update_metadata(
    root: &Path,
    path: &Path,
    format: Format,
    title: Option<&str>,
    tags: Option<Vec<String>>,
    pinned: Option<bool>,
) -> Result<VaultEntry> {
    let rel_path = index::to_rel_path(root, path)
        .ok_or_else(|| VaultError::InvalidPath(format!("路徑不在 Lore 文件庫內：{}", path.display())))?;

    let now_ms = current_time_ms();
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(&rel_path)
    };
    let sha256 = compute_sha256_file(&abs);

    let mut idx = VaultIndex::load(root);
    let entry = if let Some(mut existing) = idx.find_by_path(root, path).cloned() {
        existing.format = format;
        if let Some(t) = title {
            existing.title = t.trim().to_string();
        }
        if let Some(ts) = tags {
            existing.tags = clean_tags(&ts);
        }
        if let Some(p) = pinned {
            existing.pinned = p;
        }
        if sha256.is_some() {
            existing.sha256 = sha256;
        }
        existing.updated_ms = now_ms;
        existing
    } else {
        let parts: Vec<&str> = rel_path.split('/').collect();
        let (l1, l2, l3) = if parts.len() >= 4 {
            (
                parts[0].to_string(),
                parts[1].to_string(),
                parts[2].to_string(),
            )
        } else {
            (String::new(), String::new(), String::new())
        };
        let fallback_title = abs
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        VaultEntry {
            id: format!("v_{now_ms}_{}", short_id()),
            rel_path,
            format,
            title: title.map(|t| t.trim().to_string()).unwrap_or(fallback_title),
            l1,
            l2,
            l3,
            tags: tags.map(|ts| clean_tags(&ts)).unwrap_or_default(),
            pinned: pinned.unwrap_or(false),
            created_ms: now_ms,
            updated_ms: now_ms,
            sha256,
        }
    };

    idx.upsert(entry.clone());
    idx.save(root)?;
    Ok(entry)
}

/// Undo a previously recorded move by `move_id`:
/// - moves the file/folder back from `rec.to` to `rec.from` (refuses if `rec.from` already exists)
/// - cleans up empty directories that were created by that move (deepest first, only if empty)
/// - restores previous `VaultIndex` state and marks the move record as undone
pub fn undo_move(root: &Path, move_id: &str) -> Result<MoveRecord> {
    let moves = index::read_moves(root);
    let mut rec = moves
        .into_iter()
        .find(|m| m.move_id == move_id)
        .ok_or_else(|| VaultError::MoveNotFound(move_id.to_string()))?;

    if rec.undone {
        return Err(VaultError::UndoFailed(format!(
            "搬移紀錄 {move_id} 已經復原過了"
        )));
    }
    if !rec.to.exists() {
        return Err(VaultError::UndoFailed(format!(
            "目前位置的檔案或資料夾已不存在：{}",
            rec.to.display()
        )));
    }
    if rec.from.exists() {
        return Err(VaultError::UndoFailed(format!(
            "原始位置已存在同名檔案或資料夾：{}",
            rec.from.display()
        )));
    }

    if let Some(parent) = rec.from.parent() {
        std::fs::create_dir_all(parent)?;
    }

    move_path(&rec.to, &rec.from)?;

    for dir in rec.created_dirs.iter().rev() {
        // Only remove if empty; ignore non-empty / missing errors.
        let _ = std::fs::remove_dir(dir);
    }

    let mut idx = VaultIndex::load(root);
    idx.remove_by_path(root, &rec.to);
    if let Some(ref prev) = rec.prev_entry {
        idx.upsert(prev.clone());
    }
    idx.save(root)?;

    index::mark_move_undone(root, move_id)?;
    rec.undone = true;
    Ok(rec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_plan(l1: &str, l2: &str, l3: &str, filename: &str) -> OrganizePlan {
        OrganizePlan {
            tags: vec!["醫學影像".into(), "OCT".into(), "OCT".into()],
            l1: l1.into(),
            l2: l2.into(),
            l3: l3.into(),
            filename: filename.into(),
            confidence: 0.92,
            reason: "測試分類".into(),
            used_fallback: false,
        }
    }

    #[test]
    fn ensure_vault_initializes_structure_and_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        ensure_vault(&root, None).unwrap();

        assert!(root.join(META_DIR).is_dir());
        assert!(root.join(DRAFTS_DIR).is_dir());
        assert!(root.join(LOCAL_ONLY_MARKER).is_file());
        assert!(root.join(META_DIR).join("taxonomy.toml").is_file());

        let marker = std::fs::read_to_string(root.join(LOCAL_ONLY_MARKER)).unwrap();
        assert!(marker.contains("Never sync with git"));

        // Idempotent re-run
        ensure_vault(&root, None).unwrap();
    }

    #[test]
    fn draft_path_supports_single_files_packages_and_collisions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        ensure_vault(&root, None).unwrap();

        let p_txt = draft_path(&root, Format::Txt, None).unwrap();
        assert!(p_txt.starts_with(root.join("_drafts/txt")));
        assert_eq!(p_txt.extension().and_then(|e| e.to_str()), Some("txt"));

        let p_md = draft_path(&root, Format::Txt, Some(".md")).unwrap();
        assert_eq!(p_md.extension().and_then(|e| e.to_str()), Some("md"));

        let p_docx = draft_path(&root, Format::Word, None).unwrap();
        assert_eq!(p_docx.extension().and_then(|e| e.to_str()), Some("docx"));

        let p_tex = draft_path(&root, Format::Latex, None).unwrap();
        assert!(p_tex.starts_with(root.join("_drafts/latex")));
        assert_eq!(p_tex.extension(), None);

        // Collision: create the generated file, next call in same ms or different ms must not collide
        std::fs::write(&p_txt, "draft").unwrap();
        let p_txt2 = draft_path(&root, Format::Txt, None).unwrap();
        assert_ne!(p_txt, p_txt2);
        assert!(!p_txt2.exists());
    }

    #[test]
    fn apply_plan_single_file_collision_and_idempotent_noop() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        ensure_vault(&root, None).unwrap();

        // First file (.txt)
        let draft1 = draft_path(&root, Format::Txt, None).unwrap();
        std::fs::write(&draft1, "第一份視網膜分割研究筆記").unwrap();

        let plan = sample_plan("論文", "醫學影像", "視網膜分割", "視網膜筆記");
        let res1 = apply_plan(&root, &draft1, Format::Txt, "視網膜筆記", &plan, true).unwrap();

        assert!(res1.moved);
        assert!(!draft1.exists());
        assert!(res1.abs_path.is_file());
        assert_eq!(res1.created_dirs.len(), 3);
        assert!(res1.entry.sha256.is_some());
        assert_eq!(res1.entry.tags, vec!["醫學影像", "OCT"]);
        let fname1 = res1.abs_path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(fname1.starts_with(&format!("{}_視網膜筆記", today_ymd())));
        assert!(fname1.ends_with(".txt"));

        // Re-applying same plan to already-filed file -> no-op move, no -2 suffix!
        let res_same = apply_plan(
            &root,
            &res1.abs_path,
            Format::Txt,
            "視網膜筆記",
            &plan,
            true,
        )
        .unwrap();
        assert!(!res_same.moved);
        assert!(res_same.move_record.is_none());
        assert_eq!(res_same.abs_path, res1.abs_path);
        assert_eq!(res_same.entry.id, res1.entry.id);

        // Second distinct file with same target name -> collision gets -2 suffix
        let draft2 = draft_path(&root, Format::Txt, None).unwrap();
        std::fs::write(&draft2, "第二份研究筆記").unwrap();
        let res2 = apply_plan(&root, &draft2, Format::Txt, "視網膜筆記", &plan, true).unwrap();
        assert!(res2.moved);
        assert!(res2.created_dirs.is_empty());
        let fname2 = res2.abs_path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(fname2.ends_with("-2.txt"), "got {fname2}");

        // Word (.docx) without date prefix
        let draft_docx = draft_path(&root, Format::Word, None).unwrap();
        std::fs::write(&draft_docx, b"PK\x03\x04fake-docx").unwrap();
        let word_plan = sample_plan("工作文件", "臨床", "會議紀錄", "每週會議");
        let res_w = apply_plan(
            &root,
            &draft_docx,
            Format::Word,
            "每週會議",
            &word_plan,
            false,
        )
        .unwrap();
        assert_eq!(
            res_w.abs_path.file_name().unwrap().to_string_lossy(),
            "每週會議.docx"
        );
        assert!(res_w.entry.sha256.is_some());
    }

    #[test]
    fn apply_plan_and_undo_for_latex_directory_and_dir_cleanup() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        ensure_vault(&root, None).unwrap();

        // Create a LaTeX package directory in _drafts/latex/
        let draft_dir = draft_path(&root, Format::Latex, None).unwrap();
        std::fs::create_dir_all(draft_dir.join("figures")).unwrap();
        std::fs::write(draft_dir.join("main.tex"), "\\documentclass{article}").unwrap();
        std::fs::write(draft_dir.join("figures/fig1.png"), b"PNG").unwrap();

        let plan = sample_plan("論文", "深度學習", "擴散模型", "diffusion-paper");
        let res = apply_plan(
            &root,
            &draft_dir,
            Format::Latex,
            "Diffusion Paper",
            &plan,
            false,
        )
        .unwrap();

        assert!(res.moved);
        assert!(!draft_dir.exists());
        assert!(res.abs_path.is_dir());
        assert!(res.abs_path.join("main.tex").is_file());
        assert!(res.abs_path.join("figures/fig1.png").is_file());
        assert_eq!(res.entry.sha256, None);
        assert_eq!(res.created_dirs.len(), 3);

        let move_id = res.move_record.as_ref().unwrap().move_id.clone();

        // Undo should move LaTeX dir back AND remove all 3 empty created dirs!
        let undone = undo_move(&root, &move_id).unwrap();
        assert!(undone.undone);
        assert!(draft_dir.join("main.tex").is_file());
        assert!(draft_dir.join("figures/fig1.png").is_file());
        assert!(!res.abs_path.exists());
        assert!(!root.join("論文/深度學習/擴散模型").exists());
        assert!(!root.join("論文/深度學習").exists());
        assert!(!root.join("論文").exists());

        // Index entry should be removed since there was no prev_entry
        let idx = VaultIndex::load(&root);
        assert!(idx.entries.is_empty());

        // Double undo must fail
        assert!(matches!(
            undo_move(&root, &move_id),
            Err(VaultError::UndoFailed(_))
        ));
    }

    #[test]
    fn undo_keeps_non_empty_created_dirs_and_restores_prev_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        ensure_vault(&root, None).unwrap();

        // File 1 into 論文/AI/模型
        let src = draft_path(&root, Format::Txt, None).unwrap();
        std::fs::write(&src, "hello").unwrap();
        let plan1 = sample_plan("論文", "AI", "模型", "first");
        let res1 = apply_plan(&root, &src, Format::Txt, "First", &plan1, false).unwrap();

        // Now move res1 to a new L3 folder 論文/AI/新主題
        let plan2 = sample_plan("論文", "AI", "新主題", "first-moved");
        let res2 = apply_plan(
            &root,
            &res1.abs_path,
            Format::Txt,
            "First Moved",
            &plan2,
            false,
        )
        .unwrap();
        assert_eq!(res2.created_dirs, vec![root.join("論文/AI/新主題")]);

        // Drop a sibling file inside 論文/AI/新主題 so it is NOT empty
        let bystander = root.join("論文/AI/新主題/keep-me.txt");
        std::fs::write(&bystander, "stay").unwrap();

        let move_id2 = res2.move_record.as_ref().unwrap().move_id.clone();
        undo_move(&root, &move_id2).unwrap();

        // File moved back to res1.abs_path, prev_entry restored, non-empty dir kept!
        assert!(res1.abs_path.is_file());
        assert!(!res2.abs_path.exists());
        assert!(bystander.is_file());
        assert!(root.join("論文/AI/新主題").is_dir());

        let idx = VaultIndex::load(&root);
        let restored = idx.find_by_path(&root, &res1.abs_path).unwrap();
        assert_eq!(restored.id, res1.entry.id);
        assert_eq!(restored.title, "First");
        assert_eq!(restored.l3, "模型");
    }

    #[test]
    fn update_metadata_modifies_without_moving() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        ensure_vault(&root, None).unwrap();

        let file = root.join("隨筆筆記/日常/想法/note.txt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "content").unwrap();

        let e1 = update_metadata(
            &root,
            &file,
            Format::Txt,
            Some("初始想法"),
            Some(vec!["靈感".into()]),
            Some(true),
        )
        .unwrap();
        assert_eq!(e1.l1, "隨筆筆記");
        assert_eq!(e1.l2, "日常");
        assert_eq!(e1.l3, "想法");
        assert!(e1.pinned);
        assert_eq!(e1.tags, vec!["靈感"]);

        let e2 = update_metadata(
            &root,
            &file,
            Format::Txt,
            None,
            Some(vec!["靈感".into(), "專案".into()]),
            None,
        )
        .unwrap();
        assert_eq!(e2.id, e1.id);
        assert_eq!(e2.title, "初始想法");
        assert!(e2.pinned);
        assert_eq!(e2.tags, vec!["靈感", "專案"]);
        assert!(file.is_file());
    }

    #[test]
    fn apply_plan_rejects_invalid_segments_and_missing_src() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        ensure_vault(&root, None).unwrap();

        let missing = root.join("_drafts/txt/nope.txt");
        let plan = sample_plan("論文", "AI", "模型", "doc");
        assert!(matches!(
            apply_plan(&root, &missing, Format::Txt, "T", &plan, false),
            Err(VaultError::NotFound(_))
        ));

        let real = draft_path(&root, Format::Txt, None).unwrap();
        std::fs::write(&real, "hi").unwrap();
        let bad_plan = sample_plan("論文", "../escape", "模型", "doc");
        assert!(matches!(
            apply_plan(&root, &real, Format::Txt, "T", &bad_plan, false),
            Err(VaultError::InvalidPath(_))
        ));
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(19_783), (2024, 3, 1));
    }
}
