//! Three-tier privacy-enforced storage for L-Lab (`LoreLab`).
//!
//! - `data_dir` (`private/LoreLab/`): studies, plans, experiments, thoughts, tables,
//!   and logical dataset catalog (NEVER stores SSH keys, IPs, tokens, or raw host paths).
//! - `local_dir` (`~/Library/Application Support/LoreLab/`): hosts (`hosts.toml`),
//!   machine-local dataset locations (`locations.toml`), marked with `.lore-local-only`.

use crate::types::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const LOCAL_ONLY_MARKER: &str = ".lore-local-only";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("無法存取檔案：{0}")]
    Io(#[from] std::io::Error),
    #[error("資料格式錯誤：{0}")]
    Format(String),
    #[error("找不到資料：{0}")]
    NotFound(String),
    #[error("安全防護阻擋：{0}")]
    Guard(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DatasetsFile {
    #[serde(default)]
    datasets: Vec<Dataset>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct HostsFile {
    #[serde(default)]
    hosts: Vec<HostConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LocationsFile {
    #[serde(default)]
    locations: Vec<DatasetLocation>,
}

#[derive(Debug, Clone)]
pub struct LabStore {
    /// `private/LoreLab/` (research metadata only).
    pub data_dir: PathBuf,
    /// `~/Library/Application Support/LoreLab/` (hosts & paths, strictly local-only).
    pub local_dir: PathBuf,
}

impl LabStore {
    pub fn open(data_dir: PathBuf, local_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(data_dir.join("studies"))?;
        fs::create_dir_all(&local_dir)?;
        let marker = local_dir.join(LOCAL_ONLY_MARKER);
        if !marker.exists() {
            fs::write(&marker, "local-only: hosts and machine paths never enter git\n")?;
        }
        Ok(Self {
            data_dir,
            local_dir,
        })
    }

    /// Ensure `hosts.toml` always has at least the Local Mac entry.
    pub fn ensure_local_mac_host(&self) -> Result<Vec<HostConfig>> {
        let mut hosts = self.list_hosts()?;
        if !hosts.iter().any(|h| h.kind == HostKind::LocalMac) {
            hosts.insert(
                0,
                HostConfig {
                    id: "mac-local".into(),
                    name: "這台 Mac".into(),
                    kind: HostKind::LocalMac,
                    address: String::new(),
                    port: 22,
                    user: String::new(),
                    ssh_key_path: String::new(),
                    jump_host: String::new(),
                    work_root: dirs_home_fallback(),
                    note: "本機開發、測試小樣本與 Apple Silicon 推論".into(),
                },
            );
            self.save_hosts(&hosts)?;
        }
        Ok(hosts)
    }

    // ── Hosts (local_dir ONLY) ─────────────────────────────────────────

    pub fn list_hosts(&self) -> Result<Vec<HostConfig>> {
        let path = self.local_dir.join("hosts.toml");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path)?;
        let f: HostsFile = toml::from_str(&raw).map_err(|e| StoreError::Format(e.to_string()))?;
        Ok(f.hosts)
    }

    pub fn save_hosts(&self, hosts: &[HostConfig]) -> Result<()> {
        let f = HostsFile {
            hosts: hosts.to_vec(),
        };
        let raw = toml::to_string_pretty(&f).map_err(|e| StoreError::Format(e.to_string()))?;
        atomic_write(&self.local_dir.join("hosts.toml"), raw.as_bytes())
    }

    pub fn upsert_host(&self, host: HostConfig) -> Result<HostConfig> {
        validate_id(&host.id)?;
        let mut hosts = self.list_hosts()?;
        if let Some(pos) = hosts.iter().position(|h| h.id == host.id) {
            hosts[pos] = host.clone();
        } else {
            hosts.push(host.clone());
        }
        self.save_hosts(&hosts)?;
        Ok(host)
    }

    pub fn delete_host(&self, host_id: &str) -> Result<()> {
        let mut hosts = self.list_hosts()?;
        if hosts
            .iter()
            .any(|h| h.id == host_id && h.kind == HostKind::LocalMac)
        {
            return Err(StoreError::Guard("本機電腦為預設節點，不可移除".into()));
        }
        let before = hosts.len();
        hosts.retain(|h| h.id != host_id);
        if hosts.len() == before {
            return Err(StoreError::NotFound(format!("主機 {host_id}")));
        }
        self.save_hosts(&hosts)
    }

    // ── Logical Datasets (data_dir) & Physical Locations (local_dir) ───

    pub fn list_datasets(&self) -> Result<Vec<Dataset>> {
        let path = self.data_dir.join("datasets.toml");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path)?;
        let f: DatasetsFile =
            toml::from_str(&raw).map_err(|e| StoreError::Format(e.to_string()))?;
        Ok(f.datasets)
    }

    pub fn save_datasets(&self, datasets: &[Dataset]) -> Result<()> {
        let f = DatasetsFile {
            datasets: datasets.to_vec(),
        };
        let raw = toml::to_string_pretty(&f).map_err(|e| StoreError::Format(e.to_string()))?;
        atomic_write(&self.data_dir.join("datasets.toml"), raw.as_bytes())
    }

    pub fn upsert_dataset(&self, ds: Dataset) -> Result<Dataset> {
        validate_id(&ds.id)?;
        let mut all = self.list_datasets()?;
        if let Some(pos) = all.iter().position(|d| d.id == ds.id) {
            all[pos] = ds.clone();
        } else {
            all.push(ds.clone());
        }
        self.save_datasets(&all)?;
        Ok(ds)
    }

    pub fn list_locations(&self) -> Result<Vec<DatasetLocation>> {
        let path = self.local_dir.join("locations.toml");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path)?;
        let f: LocationsFile =
            toml::from_str(&raw).map_err(|e| StoreError::Format(e.to_string()))?;
        Ok(f.locations)
    }

    pub fn save_locations(&self, locations: &[DatasetLocation]) -> Result<()> {
        let f = LocationsFile {
            locations: locations.to_vec(),
        };
        let raw = toml::to_string_pretty(&f).map_err(|e| StoreError::Format(e.to_string()))?;
        atomic_write(&self.local_dir.join("locations.toml"), raw.as_bytes())
    }

    pub fn upsert_location(&self, mut loc: DatasetLocation) -> Result<DatasetLocation> {
        validate_id(&loc.id)?;
        // NAS archive copies are ALWAYS protected from one-click deletion.
        if loc.role == LocationRole::Archive {
            loc.protected = true;
        }
        let mut all = self.list_locations()?;
        if let Some(pos) = all.iter().position(|l| l.id == loc.id) {
            all[pos] = loc.clone();
        } else {
            all.push(loc.clone());
        }
        self.save_locations(&all)?;
        Ok(loc)
    }

    /// Evaluate whether a cached copy on a server is safe to clean up.
    /// NEVER allows cleaning up an archive or a copy without a verified archive backup.
    pub fn check_cleanup(&self, location_id: &str) -> Result<CleanupCheck> {
        let locs = self.list_locations()?;
        let hosts = self.list_hosts()?;
        let target = locs
            .iter()
            .find(|l| l.id == location_id)
            .ok_or_else(|| StoreError::NotFound(format!("位置 {location_id}")))?;

        if target.protected || target.role == LocationRole::Archive {
            return Ok(CleanupCheck {
                location_id: target.id.clone(),
                dataset_id: target.dataset_id.clone(),
                host_id: target.host_id.clone(),
                path: target.path.clone(),
                can_cleanup: false,
                has_verified_archive: true,
                archive_host_name: host_name(&hosts, &target.host_id),
                reclaimable_bytes: target.bytes,
                reason: "此位置為永久主檔（受唯讀保護），不可透過快取清理刪除。".into(),
            });
        }

        let verified_archive = locs.iter().find(|l| {
            l.dataset_id == target.dataset_id
                && l.id != target.id
                && l.role == LocationRole::Archive
                && l.status == LocationStatus::Verified
        });

        if let Some(arch) = verified_archive {
            Ok(CleanupCheck {
                location_id: target.id.clone(),
                dataset_id: target.dataset_id.clone(),
                host_id: target.host_id.clone(),
                path: target.path.clone(),
                can_cleanup: true,
                has_verified_archive: true,
                archive_host_name: host_name(&hosts, &arch.host_id),
                reclaimable_bytes: target.bytes,
                reason: format!(
                    "已確認 {} 存有完整主檔，可安全釋放此伺服器快取（需手動二次確認）。",
                    host_name(&hosts, &arch.host_id).unwrap_or_else(|| arch.host_id.clone())
                ),
            })
        } else {
            Ok(CleanupCheck {
                location_id: target.id.clone(),
                dataset_id: target.dataset_id.clone(),
                host_id: target.host_id.clone(),
                path: target.path.clone(),
                can_cleanup: false,
                has_verified_archive: false,
                archive_host_name: None,
                reclaimable_bytes: target.bytes,
                reason: "找不到已驗證完整的 NAS 永久主檔備份，系統已阻擋一鍵清理。".into(),
            })
        }
    }

    // ── Studies & Experiments (data_dir) ───────────────────────────────

    pub fn list_studies(&self) -> Result<Vec<Study>> {
        let root = self.data_dir.join("studies");
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut studies = Vec::new();
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let toml_path = entry.path().join("study.toml");
            if !toml_path.exists() {
                continue;
            }
            let raw = fs::read_to_string(&toml_path)?;
            let s: Study = toml::from_str(&raw).map_err(|e| StoreError::Format(e.to_string()))?;
            studies.push(s);
        }
        studies.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(studies)
    }

    pub fn load_study(&self, study_id: &str) -> Result<StudyBundle> {
        validate_id(study_id)?;
        let dir = self.data_dir.join("studies").join(study_id);
        let study_path = dir.join("study.toml");
        if !study_path.exists() {
            return Err(StoreError::NotFound(format!("研究專案 {study_id}")));
        }
        let study: Study = toml::from_str(&fs::read_to_string(&study_path)?)
            .map_err(|e| StoreError::Format(e.to_string()))?;
        let plans = read_json_or_default(&dir.join("plans.json"))?;
        let experiments = read_json_or_default(&dir.join("experiments.json"))?;
        let timeline = read_json_or_default(&dir.join("timeline.json"))?;
        let thoughts = read_json_or_default(&dir.join("thoughts.json"))?;
        let tables = read_json_or_default(&dir.join("tables.json"))?;
        let at = dir.join("blocks.json");
        let blocks = if at.exists() { read_json_or_default(&at)? } else { default_blocks() };
        Ok(StudyBundle {
            study,
            plans,
            experiments,
            timeline,
            thoughts,
            tables,
            blocks,
        })
    }

    pub fn save_study(&self, bundle: &StudyBundle) -> Result<()> {
        validate_id(&bundle.study.id)?;
        let dir = self.data_dir.join("studies").join(&bundle.study.id);
        fs::create_dir_all(&dir)?;
        let study_toml =
            toml::to_string_pretty(&bundle.study).map_err(|e| StoreError::Format(e.to_string()))?;
        atomic_write(&dir.join("study.toml"), study_toml.as_bytes())?;
        write_json(&dir.join("plans.json"), &bundle.plans)?;
        write_json(&dir.join("experiments.json"), &bundle.experiments)?;
        write_json(&dir.join("timeline.json"), &bundle.timeline)?;
        write_json(&dir.join("thoughts.json"), &bundle.thoughts)?;
        write_json(&dir.join("tables.json"), &bundle.tables)?;
        write_json(&dir.join("blocks.json"), &bundle.blocks)?;
        Ok(())
    }

    pub fn delete_study(&self, study_id: &str) -> Result<()> {
        validate_id(study_id)?;
        let dir = self.data_dir.join("studies").join(study_id);
        if !dir.exists() {
            return Err(StoreError::NotFound(format!("研究專案 {study_id}")));
        }
        let trash = self.data_dir.join("trash");
        fs::create_dir_all(&trash)?;
        let stamp = chrono::Utc::now().format("%Y%m%d%H%M%S");
        fs::rename(&dir, trash.join(format!("{study_id}-{stamp}")))?;
        Ok(())
    }

    /// Resolve a study's bound datasets into host-specific paths (`alias -> (dataset, Option<location>)`).
    pub fn resolve_study_paths(
        &self,
        study: &Study,
        host_id: &str,
    ) -> Result<Vec<(String, Dataset, Option<DatasetLocation>)>> {
        let datasets = self.list_datasets()?;
        let locations = self.list_locations()?;
        let mut out = Vec::new();
        for (alias, ds_id) in &study.dataset_bindings {
            if let Some(ds) = datasets.iter().find(|d| &d.id == ds_id) {
                let loc = locations
                    .iter()
                    .find(|l| l.dataset_id == ds.id && l.host_id == host_id)
                    .cloned();
                out.push((alias.clone(), ds.clone(), loc));
            }
        }
        Ok(out)
    }
}

fn host_name(hosts: &[HostConfig], id: &str) -> Option<String> {
    hosts.iter().find(|h| h.id == id).map(|h| h.name.clone())
}

fn dirs_home_fallback() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "~".into())
}

pub fn validate_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(StoreError::Guard(format!("無效識別碼：{id}")));
    }
    Ok(())
}

fn read_json_or_default<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T> {
    if !path.exists() {
        return Ok(T::default());
    }
    let raw = fs::read_to_string(path)?;
    serde_json::from_str(&raw).map_err(|e| StoreError::Format(e.to_string()))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let raw = serde_json::to_vec_pretty(value).map_err(|e| StoreError::Format(e.to_string()))?;
    atomic_write(path, &raw)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::seed_demo_store;

    #[test]
    fn saves_at_the_same_time_do_not_share_a_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        std::thread::scope(|t| {
            for _ in 0..8 {
                t.spawn(|| (0..100).for_each(|_| atomic_write(&path, b"whole").unwrap()));
            }
        });
        assert_eq!(fs::read(&path).unwrap(), b"whole");
    }

    #[test]
    fn enforces_privacy_split_and_archive_cleanup_guard() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("private_lab");
        let local = dir.path().join("local_app_support");
        let store = LabStore::open(data.clone(), local.clone()).unwrap();
        seed_demo_store(&store).unwrap();

        // Hosts & paths live strictly in local_dir with .lore-local-only marker.
        assert!(local.join(LOCAL_ONLY_MARKER).exists());
        assert!(local.join("hosts.toml").exists());
        assert!(local.join("locations.toml").exists());
        assert!(!data.join("hosts.toml").exists());
        assert!(!data.join("locations.toml").exists());

        // Archive location cannot be cleaned up.
        let arch_check = store.check_cleanup("loc_nas_img").unwrap();
        assert!(!arch_check.can_cleanup);

        // Hot cache WITH verified NAS archive CAN be cleaned up (after confirm).
        let cache_check = store.check_cleanup("loc_gpu_img").unwrap();
        assert!(cache_check.can_cleanup);
        assert!(cache_check.has_verified_archive);

        // Orphan cache WITHOUT NAS archive is blocked!
        store
            .upsert_location(DatasetLocation {
                id: "loc_orphan".into(),
                dataset_id: "ds_orphan".into(),
                host_id: "gpu-01".into(),
                path: "/data/orphan".into(),
                role: LocationRole::HotCache,
                file_count: Some(100),
                bytes: Some(1024),
                fingerprint: "fp".into(),
                verified_at: Some("2026-12-21T08:00:00Z".into()),
                status: LocationStatus::Verified,
                protected: false,
            })
            .unwrap();
        let orphan = store.check_cleanup("loc_orphan").unwrap();
        assert!(!orphan.can_cleanup);
        assert!(!orphan.has_verified_archive);
    }
}
