//! Campus-safe upload domain types, deterministic transfer-mode resolution,
//! and local path scanning.
//!
//! Privacy boundary: `UploadJob` contains machine-local paths (`local_paths`)
//! and remote paths (`remote_dest`), so persisted upload queues belong ONLY in
//! local `Application Support/LoreLab/` (`.lore-local-only`), never in `private/`.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 4 MiB threshold used by `Auto` mode to distinguish many small files from
/// larger files that benefit from resumable `rsync`.
pub const AUTO_TAR_SMALL_AVG_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferMode {
    #[default]
    Auto,
    TarStream,
    Rsync,
}

/// Deterministic `Auto` heuristic:
/// - Choose `TarStream` when `total_files >= 20` or `(total_files >= 10 && avg_bytes < 4 MiB)`.
/// - Otherwise choose `Rsync` (resumable, ideal for large files or a handful of items).
pub fn resolve_mode(total_files: u64, total_bytes: u64, _has_dir: bool) -> TransferMode {
    if total_files >= 20 {
        return TransferMode::TarStream;
    }
    if total_files >= 10
        && (total_bytes as u128) < (total_files as u128) * (AUTO_TAR_SMALL_AVG_BYTES as u128)
    {
        return TransferMode::TarStream;
    }
    TransferMode::Rsync
}

impl TransferMode {
    /// Resolve `Auto` deterministically; preserve explicit `TarStream` / `Rsync`.
    pub fn resolve_mode(self, total_files: u64, total_bytes: u64, has_dir: bool) -> TransferMode {
        match self {
            Self::Auto => resolve_mode(total_files, total_bytes, has_dir),
            explicit => explicit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverwritePolicy {
    #[default]
    Skip,
    Overwrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadStatus {
    #[default]
    Queued,
    Scheduled,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

impl UploadStatus {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Scheduled | Self::Running)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadPreflight {
    pub local_paths: Vec<String>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub chosen_mode: TransferMode,
    pub remote_dest: String,
    pub remote_free_bytes: Option<u64>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    pub fits: bool,
    pub command_preview: String,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UploadProgress {
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub pct: f64,
    pub speed_bps: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UploadJob {
    pub id: String,
    pub host_id: String,
    pub host_name: String,
    pub local_paths: Vec<String>,
    pub remote_dest: String,
    pub mode: TransferMode,
    pub resolved_mode: TransferMode,
    #[serde(default)]
    pub bwlimit_kbps: Option<u32>,
    #[serde(default)]
    pub scheduled_at: Option<String>,
    #[serde(default)]
    pub overwrite: OverwritePolicy,
    pub status: UploadStatus,
    pub created_at: String,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub progress: UploadProgress,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub command_preview: String,
}

/// Normalize a local path by stripping trailing slashes while preserving root `/`.
fn strip_trailing_sep(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() && s.starts_with('/') {
        PathBuf::from("/")
    } else {
        PathBuf::from(trimmed)
    }
}

/// Scan local files/directories for upload preflight.
///
/// Returns `(total_files, total_bytes, has_dir, top_level_names)`.
/// Rejects empty lists, empty paths, missing paths, and root/invalid paths.
/// Uses `symlink_metadata` inside directories so cyclic symlinks cannot loop.
pub fn scan_local_paths(paths: &[PathBuf]) -> Result<(u64, u64, bool, Vec<String>), String> {
    if paths.is_empty() {
        return Err("請至少選擇一個要上傳的本機檔案或資料夾".into());
    }

    let mut total_files: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut has_dir = false;
    let mut top_names: Vec<String> = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    for raw in paths {
        if raw.as_os_str().is_empty() || raw.to_string_lossy().trim().is_empty() {
            return Err("包含空的本機路徑".into());
        }
        let path = strip_trailing_sep(raw);
        let meta = std::fs::metadata(&path)
            .map_err(|_| format!("找不到或無法讀取本機路徑：{}", raw.display()))?;

        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && *n != "." && *n != "..")
            .ok_or_else(|| format!("不支援上傳根目錄或無效路徑：{}", raw.display()))?
            .to_string();

        if seen_names.insert(name.clone()) {
            top_names.push(name);
        }

        if meta.is_file() {
            total_files = total_files.saturating_add(1);
            total_bytes = total_bytes.saturating_add(meta.len());
        } else if meta.is_dir() {
            has_dir = true;
            let mut stack = vec![path];
            while let Some(dir) = stack.pop() {
                let rd = std::fs::read_dir(&dir)
                    .map_err(|e| format!("無法讀取資料夾 {}：{e}", dir.display()))?;
                for entry in rd {
                    let entry = entry
                        .map_err(|e| format!("無法讀取資料夾項目 {}：{e}", dir.display()))?;
                    let entry_path = entry.path();
                    let child_meta = std::fs::symlink_metadata(&entry_path).map_err(|e| {
                        format!("無法讀取檔案資訊 {}：{e}", entry_path.display())
                    })?;
                    let ft = child_meta.file_type();
                    if ft.is_dir() {
                        stack.push(entry_path);
                    } else if ft.is_file() || ft.is_symlink() {
                        total_files = total_files.saturating_add(1);
                        total_bytes = total_bytes.saturating_add(child_meta.len());
                    }
                }
            }
        } else {
            return Err(format!("不支援上傳此類型項目：{}", raw.display()));
        }
    }

    Ok((total_files, total_bytes, has_dir, top_names))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_mode_follows_deterministic_thresholds() {
        const MIB: u64 = 1024 * 1024;
        // >= 20 files -> always TarStream regardless of average size
        assert_eq!(resolve_mode(20, 20 * 100 * MIB, true), TransferMode::TarStream);
        assert_eq!(resolve_mode(25, 25 * 10 * MIB, false), TransferMode::TarStream);

        // 10..=19 files with avg < 4 MiB -> TarStream
        assert_eq!(resolve_mode(10, 10 * 4 * MIB - 1, false), TransferMode::TarStream);
        assert_eq!(resolve_mode(15, 15 * 2 * MIB, true), TransferMode::TarStream);

        // 10..=19 files with avg >= 4 MiB -> Rsync
        assert_eq!(resolve_mode(10, 10 * 4 * MIB, false), TransferMode::Rsync);
        assert_eq!(resolve_mode(19, 19 * 5 * MIB, true), TransferMode::Rsync);

        // < 10 files -> Rsync even if tiny
        assert_eq!(resolve_mode(9, 9 * 1024, false), TransferMode::Rsync);
        assert_eq!(resolve_mode(1, 500 * MIB, false), TransferMode::Rsync);
        assert_eq!(resolve_mode(0, 0, true), TransferMode::Rsync);

        // Explicit mode overrides Auto heuristic
        assert_eq!(TransferMode::Rsync.resolve_mode(500, 1024, true), TransferMode::Rsync);
        assert_eq!(TransferMode::TarStream.resolve_mode(1, 500 * MIB, false), TransferMode::TarStream);
        assert_eq!(TransferMode::Auto.resolve_mode(20, 20 * MIB, true), TransferMode::TarStream);
    }

    #[test]
    fn serde_uses_snake_case_and_expected_defaults() {
        assert_eq!(serde_json::to_string(&TransferMode::Auto).unwrap(), "\"auto\"");
        assert_eq!(serde_json::to_string(&TransferMode::TarStream).unwrap(), "\"tar_stream\"");
        assert_eq!(serde_json::to_string(&TransferMode::Rsync).unwrap(), "\"rsync\"");
        assert_eq!(OverwritePolicy::default(), OverwritePolicy::Skip);
        assert_eq!(serde_json::to_string(&OverwritePolicy::Skip).unwrap(), "\"skip\"");
        assert_eq!(serde_json::to_string(&OverwritePolicy::Overwrite).unwrap(), "\"overwrite\"");
        assert_eq!(serde_json::to_string(&UploadStatus::Cancelled).unwrap(), "\"cancelled\"");
        assert!(UploadStatus::Running.is_active());
        assert!(UploadStatus::Scheduled.is_active());
        assert!(UploadStatus::Done.is_terminal());
        assert!(UploadStatus::Failed.is_terminal());
        assert!(!UploadStatus::Paused.is_terminal());
    }

    #[test]
    fn scan_local_paths_counts_files_bytes_dirs_and_rejects_bad_inputs() {
        assert!(scan_local_paths(&[]).is_err());
        assert!(scan_local_paths(&[PathBuf::from("")]).is_err());
        assert!(scan_local_paths(&[PathBuf::from("/")]).is_err());

        let tmp = tempfile::tempdir().unwrap();
        assert!(scan_local_paths(&[tmp.path().join("does_not_exist")]).is_err());

        let single = tmp.path().join("weights.bin");
        std::fs::write(&single, vec![1u8; 1024]).unwrap();

        let dir = tmp.path().join("dataset");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "hello").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "world!").unwrap();

        let (files, bytes, has_dir, names) =
            scan_local_paths(&[single.clone(), dir.clone()]).unwrap();
        assert_eq!(files, 3);
        assert_eq!(bytes, 1024 + 5 + 6);
        assert!(has_dir);
        assert_eq!(names, vec!["weights.bin".to_string(), "dataset".to_string()]);

        let (files_only, bytes_only, has_dir_only, names_only) =
            scan_local_paths(&[single]).unwrap();
        assert_eq!(files_only, 1);
        assert_eq!(bytes_only, 1024);
        assert!(!has_dir_only);
        assert_eq!(names_only, vec!["weights.bin".to_string()]);
    }

    #[tokio::test]
    async fn fake_backend_upload_supports_preflight_conflicts_fail_and_cancel() {
        use crate::fake::{sample_hosts, FakeHostBackend};
        use crate::traits::HostBackend;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("model.pt");
        std::fs::write(&f, vec![9u8; 2048]).unwrap();

        let host = sample_hosts()[1].clone();
        let fake = FakeHostBackend::default();
        *fake.upload_conflicts.lock().unwrap() = vec!["model.pt".into()];
        *fake.upload_remote_free_bytes.lock().unwrap() = Some(1024);

        let pre = fake
            .preflight_upload(
                &host,
                &[f.clone()],
                "~/models",
                TransferMode::Auto,
                Some(5120),
                OverwritePolicy::Skip,
            )
            .await
            .unwrap();
        assert_eq!(pre.chosen_mode, TransferMode::Rsync);
        assert_eq!(pre.conflicts, vec!["model.pt".to_string()]);
        assert!(!pre.fits);
        assert!(pre.warnings.len() >= 2);

        let job = UploadJob {
            id: "up_1".into(),
            host_id: host.id.clone(),
            host_name: host.name.clone(),
            local_paths: vec![f.to_string_lossy().into_owned()],
            remote_dest: "~/models".into(),
            mode: TransferMode::Auto,
            resolved_mode: TransferMode::Rsync,
            bwlimit_kbps: Some(5120),
            scheduled_at: None,
            overwrite: OverwritePolicy::Skip,
            status: UploadStatus::Running,
            created_at: "2026-12-29T00:00:00Z".into(),
            started_at: None,
            ended_at: None,
            progress: UploadProgress {
                files_total: 1,
                bytes_total: 2048,
                ..Default::default()
            },
            error: None,
            command_preview: pre.command_preview,
        };

        // Normal completion
        let done = fake
            .run_upload(&host, &job, Arc::new(AtomicBool::new(false)), Arc::new(|_| {}))
            .await
            .unwrap();
        assert_eq!(done.pct, 100.0);
        assert_eq!(*fake.upload_runs.lock().unwrap(), vec!["up_1".to_string()]);

        // Failure hook
        *fake.upload_fail.lock().unwrap() = Some("連線被拒".into());
        assert_eq!(
            fake.run_upload(&host, &job, Arc::new(AtomicBool::new(false)), Arc::new(|_| {}))
                .await
                .unwrap_err(),
            "連線被拒"
        );
        *fake.upload_fail.lock().unwrap() = None;

        // Cancel during async delay on single-threaded tokio runtime
        *fake.upload_delay_ms.lock().unwrap() = 200;
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = Arc::clone(&cancel);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            c2.store(true, Ordering::Relaxed);
        });
        let err = fake
            .run_upload(&host, &job, cancel, Arc::new(|_| {}))
            .await
            .unwrap_err();
        assert!(err.contains("取消"), "{err}");
    }
}
