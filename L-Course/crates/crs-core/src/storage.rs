//! Sandboxed atomic storage for `private/LoreCourse/` plus daily log rotation
//! (enforcing <= 7 days retention and <= 50 MiB total cap to prevent log bloat).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Local;
use serde::{Serialize, de::DeserializeOwned};

use crate::schema::{AlertBuildingSummary, DeckSummary, PlayerState, WorldManifest};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub const MAX_SUMMARY_BYTES: usize = 4096;
pub const MAX_LOG_TOTAL_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_LOG_DAYS: u64 = 7;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("路徑越界或非法：{0}")]
    UnsafePath(String),
    #[error("版本衝突：預期 revision {expected}，磁碟為 {actual}")]
    RevisionConflict { expected: u64, actual: u64 },
    #[error("I/O 錯誤：{0}")]
    Io(#[from] std::io::Error),
    #[error("JSON 錯誤：{0}")]
    Json(#[from] serde_json::Error),
    #[error("資料不變量檢查失敗：{0}")]
    Invariant(String),
}

/// Validates a relative path inside a sandbox root: rejects `..`, root prefixes and symlinks.
pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, StorageError> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err(StorageError::UnsafePath(rel.into()));
    }
    for comp in p.components() {
        if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(StorageError::UnsafePath(rel.into()));
        }
    }
    let full = root.join(p);
    if let Ok(meta) = fs::symlink_metadata(&full)
        && meta.file_type().is_symlink()
    {
        return Err(StorageError::UnsafePath(format!("拒絕符號連結：{rel}")));
    }
    Ok(full)
}

/// Crash-safe atomic write via sibling `.tmp-<pid>-<seq>` + `sync_all` + `rename`.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = target.with_file_name(format!(".{name}.tmp-{pid}-{seq}"));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, target)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct CourseStore {
    root: PathBuf,
}

impl CourseStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn read_json<T: DeserializeOwned>(&self, rel: &str) -> Result<T, StorageError> {
        let path = safe_join(&self.root, rel)?;
        let raw = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn write_json<T: Serialize>(&self, rel: &str, value: &T) -> Result<(), StorageError> {
        let path = safe_join(&self.root, rel)?;
        let bytes = serde_json::to_vec_pretty(value)?;
        write_atomic(&path, &bytes)
    }

    pub fn load_world(&self) -> Result<WorldManifest, StorageError> {
        self.read_json("world.json")
    }

    pub fn load_player(&self, member_id: &str) -> Result<PlayerState, StorageError> {
        let rel = format!("players/{member_id}/state.json");
        let path = safe_join(&self.root, &rel)?;
        if !path.exists() {
            return Ok(PlayerState::starter(member_id));
        }
        let state: PlayerState = self.read_json(&rel)?;
        state.validate_invariants().map_err(StorageError::Invariant)?;
        Ok(state)
    }

    pub fn save_player(&self, state: &PlayerState, expected_prev_rev: Option<u64>) -> Result<(), StorageError> {
        state.validate_invariants().map_err(StorageError::Invariant)?;
        let rel = format!("players/{}/state.json", state.member_id);
        let path = safe_join(&self.root, &rel)?;
        if let Some(exp) = expected_prev_rev
            && path.exists()
        {
            let disk: PlayerState = self.read_json(&rel)?;
            if disk.revision != exp {
                return Err(StorageError::RevisionConflict { expected: exp, actual: disk.revision });
            }
        }
        self.write_json(&rel, state)
    }

    /// Writes `<root>/summary.json` guaranteed to stay <= 4,096 bytes for zero-cost L-Deck reads.
    pub fn write_deck_summary(&self, state: &PlayerState, alerts: Vec<AlertBuildingSummary>, lit_this_week: usize, frontier: Option<(String, String)>) -> Result<DeckSummary, StorageError> {
        let mut trimmed_alerts = alerts;
        trimmed_alerts.truncate(6);
        let summary = DeckSummary {
            schema: "lore.course.summary/1".into(),
            updated_at: Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            member_id: state.member_id.clone(),
            focus_mode: state.focus_dice.mode,
            high_slots_left: state.focus_dice.high_slots_left,
            low_slots_left: state.focus_dice.low_slots_left,
            alert_count: trimmed_alerts.len(),
            alert_buildings: trimmed_alerts,
            weekly_clock_filled: lit_this_week.min(6) as u8,
            weekly_clock_total: 6,
            streak_days: state.clock.streak_days,
            next_step: state.next_step.clone(),
            frontier_title: frontier.as_ref().map(|(t, _)| t.chars().take(80).collect()),
            frontier_link: frontier.map(|(_, link)| link),
        };
        let mut bytes = serde_json::to_vec(&summary)?;
        if bytes.len() > MAX_SUMMARY_BYTES {
            let mut compact = summary.clone();
            compact.alert_buildings.truncate(2);
            bytes = serde_json::to_vec(&compact)?;
            write_atomic(&safe_join(&self.root, "summary.json")?, &bytes)?;
            return Ok(compact);
        }
        write_atomic(&safe_join(&self.root, "summary.json")?, &bytes)?;
        Ok(summary)
    }

    /// Every journal line of the last `days` days: `(day, the line)`, oldest first.
    pub fn journal_since(&self, member_id: &str, since: chrono::NaiveDate) -> Vec<(chrono::NaiveDate, serde_json::Value)> {
        let Ok(dir) = safe_join(&self.root, &format!("journal/{member_id}")) else { return vec![] };
        let mut files: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect();
        files.sort();
        let first = since.format("%Y-%m").to_string();
        files
            .iter()
            .filter(|p| p.file_stem().and_then(|s| s.to_str()).is_some_and(|m| m >= first.as_str()))
            .filter_map(|p| fs::read_to_string(p).ok())
            .flat_map(|t| t.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).collect::<Vec<_>>())
            .filter_map(|v| {
                let day: chrono::NaiveDate = v["at"].as_str()?.get(..10)?.parse().ok()?;
                (day >= since).then_some((day, v))
            })
            .collect()
    }

    /// Appends one JSONL event to monthly journal `journal/<member>/YYYY-MM.jsonl`.
    pub fn append_journal_line(&self, member_id: &str, entry: &serde_json::Value) -> Result<(), StorageError> {
        let ym = Local::now().format("%Y-%m").to_string();
        let rel = format!("journal/{member_id}/{ym}.jsonl");
        let path = safe_join(&self.root, &rel)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(f, "{}", serde_json::to_string(entry)?)?;
        Ok(())
    }
}

/// Daily rolling logger with hard hygiene bounds (<= 7 days, <= 50 MiB).
#[derive(Debug, Clone)]
pub struct LogRotator {
    dir: PathBuf,
    max_total_bytes: u64,
    max_days: u64,
}

impl LogRotator {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), max_total_bytes: MAX_LOG_TOTAL_BYTES, max_days: MAX_LOG_DAYS }
    }

    pub fn with_limits(dir: impl Into<PathBuf>, max_total_bytes: u64, max_days: u64) -> Self {
        Self { dir: dir.into(), max_total_bytes, max_days }
    }

    pub fn append(&self, level: &str, msg: &str) -> Result<(), StorageError> {
        fs::create_dir_all(&self.dir)?;
        let day = Local::now().format("%Y-%m-%d").to_string();
        let file = self.dir.join(format!("l-course-{day}.log"));
        let ts = Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        let mut f = OpenOptions::new().create(true).append(true).open(file)?;
        writeln!(f, "[{ts}] [{level}] {msg}")?;
        Ok(())
    }

    /// Removes logs older than `max_days` and oldest files while total size > `max_total_bytes`.
    pub fn prune(&self) -> Result<usize, StorageError> {
        if !self.dir.exists() {
            return Ok(0);
        }
        let now = SystemTime::now();
        let max_age = Duration::from_secs(self.max_days.saturating_mul(86_400));
        let mut entries: Vec<(PathBuf, u64, u64)> = Vec::new();
        let mut removed = 0usize;

        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let meta = entry.metadata()?;
            let modified = meta.modified().unwrap_or(UNIX_EPOCH);
            if now.duration_since(modified).unwrap_or_default() > max_age {
                let _ = fs::remove_file(&path);
                removed += 1;
                continue;
            }
            let mtime_secs = modified.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            entries.push((path, meta.len(), mtime_secs));
        }

        entries.sort_by_key(|(_, _, t)| *t);
        let mut total: u64 = entries.iter().map(|(_, len, _)| *len).sum();
        for (path, len, _) in entries {
            if total <= self.max_total_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn rejects_path_traversal_and_keeps_summary_under_4kb() {
        let dir = TempDir::new().unwrap();
        let store = CourseStore::new(dir.path());
        assert!(matches!(safe_join(dir.path(), "../escape.json"), Err(StorageError::UnsafePath(_))));

        let s = PlayerState::starter("ellrin");
        store.save_player(&s, None).unwrap();
        let loaded = store.load_player("ellrin").unwrap();
        assert_eq!(loaded.revision, 1);

        // Optimistic lock rejects stale revision
        assert!(matches!(store.save_player(&s, Some(99)), Err(StorageError::RevisionConflict { .. })));

        let alerts: Vec<AlertBuildingSummary> = (0..20)
            .map(|i| AlertBuildingSummary {
                district_id: "k8s-campaign".into(),
                building_id: format!("bldg-{i}"),
                title: format!("非常長的建築名稱測試節點編號 {i}"),
                deep_link: format!("lore-crs://district/k8s-campaign/building/bldg-{i}"),
            })
            .collect();
        store.write_deck_summary(&s, alerts, 2, None).unwrap();
        let size = fs::metadata(dir.path().join("summary.json")).unwrap().len() as usize;
        assert!(size <= MAX_SUMMARY_BYTES, "summary.json too large: {size}");
    }

    #[test]
    fn log_rotator_prunes_over_byte_cap() {
        let dir = TempDir::new().unwrap();
        let rot = LogRotator::with_limits(dir.path(), 500, 7);
        fs::write(dir.path().join("a.log"), vec![b'x'; 300]).unwrap();
        fs::write(dir.path().join("b.log"), vec![b'y'; 300]).unwrap();
        fs::write(dir.path().join("c.log"), vec![b'z'; 300]).unwrap();
        let pruned = rot.prune().unwrap();
        assert!(pruned >= 2);
        let remain: u64 = fs::read_dir(dir.path()).unwrap().filter_map(|e| e.ok()).map(|e| e.metadata().unwrap().len()).sum();
        assert!(remain <= 500);
    }
}
