//! Domain types for L-Lab (`LoreLab`).
//!
//! Privacy boundary:
//! - `Study`, `PlanVersion`, `Experiment`, `RunRecord`, `ThoughtRecord`,
//!   `TimelineRecord`, `TableSpec`, and logical `Dataset` metadata live in
//!   `private/LoreLab/` (no secrets, no raw IPs, no machine-local paths).
//! - `HostConfig` and `DatasetLocation` live strictly in local
//!   `Application Support/LoreLab/` (`.lore-local-only`, never pushed to git).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ───────────────────────────── Hosts & Telemetry ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKind {
    LocalMac,
    GpuServer,
    Nas,
}

impl HostKind {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::LocalMac => "本機電腦",
            Self::GpuServer => "算力伺服器",
            Self::Nas => "資料倉儲 NAS",
        }
    }
}

/// Stored ONLY in local Application Support (`hosts.toml`), never in `private/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostConfig {
    pub id: String,
    pub name: String,
    pub kind: HostKind,
    /// Empty for `LocalMac`.
    #[serde(default)]
    pub address: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub user: String,
    /// Path under `~/.ssh/` (metadata path only, never key contents).
    #[serde(default)]
    pub ssh_key_path: String,
    #[serde(default)]
    pub jump_host: String,
    #[serde(default)]
    pub work_root: String,
    #[serde(default)]
    pub note: String,
}

fn default_ssh_port() -> u16 {
    22
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuStat {
    pub index: usize,
    pub name: String,
    pub util_pct: f64,
    pub vram_used_gb: f64,
    pub vram_total_gb: f64,
    pub temp_c: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostMetrics {
    pub host_id: String,
    pub online: bool,
    pub checked_at: String,
    pub cpu_pct: Option<f64>,
    pub ram_used_gb: Option<f64>,
    pub ram_total_gb: Option<f64>,
    pub disk_used_gb: Option<f64>,
    pub disk_total_gb: Option<f64>,
    #[serde(default)]
    pub disk_mount: String,
    #[serde(default)]
    pub gpus: Vec<GpuStat>,
    #[serde(default)]
    pub active_tmux: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticStep {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
    #[serde(default)]
    pub fix_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticReport {
    pub host_id: String,
    pub all_ok: bool,
    pub checked_at: String,
    pub steps: Vec<DiagnosticStep>,
}

// ───────────────────────────── Setup Wizards ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshKeyInfo {
    pub name: String,
    pub public_path: String,
    pub private_path: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub public_key_line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshConfigEntry {
    pub alias: String,
    #[serde(default)]
    pub host_name: String,
    #[serde(default)]
    pub user: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub identity_file: String,
    #[serde(default)]
    pub proxy_jump: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubStatus {
    pub gh_installed: bool,
    pub authenticated: bool,
    pub username: Option<String>,
    pub ssh_ok: bool,
    pub detail: String,
    #[serde(default)]
    pub next_step: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubRepoItem {
    pub full_name: String,
    pub description: String,
    pub private: bool,
    pub ssh_url: String,
    pub default_branch: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Agy,
    Codex,
    Claude,
}

impl AgentKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Agy => "Antigravity (agy)",
            Self::Codex => "Codex (codex)",
            Self::Claude => "Claude Code (claude)",
        }
    }

    pub fn cli_name(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub fn all() -> [Self; 3] {
        [Self::Agy, Self::Codex, Self::Claude]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentSafetyMode {
    PlanReadOnly,
    #[default]
    WorkspaceEdit,
    FullWithConfirm,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub kind: AgentKind,
    pub name: String,
    pub host_id: String,
    pub installed: bool,
    pub version: Option<String>,
    pub logged_in: bool,
    pub account_hint: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    pub binary_path: Option<String>,
    pub detail: String,
    #[serde(default)]
    pub install_hint: Option<String>,
    #[serde(default)]
    pub login_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginGuidance {
    pub kind: String,
    pub host_id: String,
    pub started: bool,
    pub verification_url: Option<String>,
    pub device_code: Option<String>,
    pub command_preview: String,
    pub message: String,
}

// ───────────────────────────── Datasets (Non-Destructive) ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationRole {
    Archive,
    HotCache,
    DevSubset,
}

impl LocationRole {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Archive => "永久主檔",
            Self::HotCache => "高速快取",
            Self::DevSubset => "本機小樣本",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationStatus {
    Verified,
    Stale,
    Missing,
    Unchecked,
}

/// Logical dataset catalog entry (`private/LoreLab/datasets.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dataset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub default_env_var: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Machine-local path mapping (`Application Support/LoreLab/locations.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetLocation {
    pub id: String,
    pub dataset_id: String,
    pub host_id: String,
    pub path: String,
    pub role: LocationRole,
    #[serde(default)]
    pub file_count: Option<u64>,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub verified_at: Option<String>,
    #[serde(default = "default_loc_status")]
    pub status: LocationStatus,
    /// True for NAS archive copies: L-Lab refuses one-click deletion.
    #[serde(default)]
    pub protected: bool,
}

fn default_loc_status() -> LocationStatus {
    LocationStatus::Unchecked
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPreview {
    pub dataset_id: String,
    pub from_host: String,
    pub to_host: String,
    pub from_path: String,
    pub to_path: String,
    pub files_to_copy: u64,
    pub bytes_to_copy: u64,
    pub dest_free_bytes: Option<u64>,
    pub fits: bool,
    pub command_preview: String,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupCheck {
    pub location_id: String,
    pub dataset_id: String,
    pub host_id: String,
    pub path: String,
    pub can_cleanup: bool,
    pub has_verified_archive: bool,
    pub archive_host_name: Option<String>,
    pub reclaimable_bytes: Option<u64>,
    pub reason: String,
}

// ───────────────────────────── Studies & Experiments ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Study {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub summary: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub chron_project_id: Option<String>,
    #[serde(default)]
    pub paper_name: Option<String>,
    #[serde(default)]
    pub repo_url: Option<String>,
    #[serde(default)]
    pub repo_branch: Option<String>,
    #[serde(default)]
    pub default_host_id: Option<String>,
    #[serde(default)]
    pub work_dir: Option<String>,
    /// Logical alias -> dataset_id (e.g. `train_set` -> `ds_cxr_v2`).
    #[serde(default)]
    pub dataset_bindings: BTreeMap<String, String>,
    #[serde(default)]
    pub chron_auto_sync: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanVersion {
    pub version: usize,
    pub created_at: String,
    pub title: String,
    #[serde(default)]
    pub hypothesis: String,
    #[serde(default)]
    pub variables: Vec<String>,
    #[serde(default)]
    pub metrics_plan: Vec<String>,
    pub markdown: String,
    #[serde(default)]
    pub synced_hosts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Planned,
    Running,
    Done,
    Failed,
    /// The author stopped it.
    Stopped,
    /// The machine slept, restarted or lost it: it never ended by itself.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricPoint {
    pub step: u64,
    pub label: String,
    pub values: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub exp_id: String,
    pub seed: u64,
    pub host_id: String,
    #[serde(default)]
    pub gpu_ids: String,
    #[serde(default)]
    pub command: String,
    /// The folder it ran in, offered again for the next run.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(default)]
    pub git_sha: String,
    #[serde(default)]
    pub git_dirty: bool,
    #[serde(default)]
    pub config: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub dataset_fingerprints: BTreeMap<String, String>,
    #[serde(default)]
    pub tmux_session: Option<String>,
    pub started_at: String,
    #[serde(default)]
    pub ended_at: Option<String>,
    pub status: RunStatus,
    #[serde(default)]
    pub metrics_history: Vec<MetricPoint>,
    #[serde(default)]
    pub final_metrics: BTreeMap<String, f64>,
    #[serde(default)]
    pub checkpoint_path: Option<String>,
    #[serde(default)]
    pub log_excerpt: String,
    #[serde(default)]
    pub anomaly: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Experiment {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub change: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default = "default_true")]
    pub purpose_sure: bool,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Primary metric key in `RunRecord.final_metrics` (e.g. `Dice`).
    #[serde(default)]
    pub primary_metric: String,
    #[serde(default)]
    pub primary_unit: String,
    #[serde(default = "default_decimals")]
    pub decimals: usize,
    #[serde(default)]
    pub higher_is_better: bool,
    pub status: RunStatus,
    #[serde(default)]
    pub runs: Vec<RunRecord>,
    /// Optional explicit text override (only when run metrics are non-numeric).
    #[serde(default)]
    pub manual_result: Option<String>,
}

fn default_true() -> bool {
    true
}
fn default_decimals() -> usize {
    2
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineRecord {
    pub step: usize,
    pub what: String,
    #[serde(default)]
    pub observed: String,
    #[serde(default)]
    pub changed: String,
    #[serde(default)]
    pub exp_id: Option<String>,
    /// RFC 3339; empty in an entry made before there were dates.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
    /// The author's own reason. Empty = not given: shown as such, never made up, or in months nobody
    /// knows why the data was cut.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The kind of the block it is about (`data`, `method`, …, or a block's id).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// `author`, or the CLI that did it (`claude`, `codex`, `agy`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// What a newer version wrote here: kept, or saving a study would drop it.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// One block of the study page. Every block is this one shape, the built-in ones too: the author adds
/// kinds nobody planned for, and they must not need new code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    /// `data`, `method`, `test`, `metrics` hold fields; `experiments`, `timeline`, `notes` are drawn from
    /// the study itself; anything else (`custom`) holds fields.
    pub kind: String,
    pub title: String,
    /// Takes the whole row; else half of it.
    #[serde(default)]
    pub wide: bool,
    #[serde(default)]
    pub fields: Vec<BlockField>,
    /// `` = the author's; `asked` = an agent is on it; `draft` = filled in, waiting for the author's yes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockField {
    pub label: String,
    #[serde(default)]
    pub value: String,
    /// `` = text; `equation` = LaTeX; `path` = where something lies, which never leaves for a paper.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub form: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Blocks drawn from the study itself: no fields of their own.
pub const DRAWN_BLOCKS: [&str; 3] = ["experiments", "timeline", "notes"];

/// The page of a study that has no blocks file yet.
pub fn default_blocks() -> Vec<Block> {
    let b = |kind: &str, title: &str, wide: bool, fields: &[(&str, &str)]| Block {
        id: kind.into(),
        kind: kind.into(),
        title: title.into(),
        wide,
        fields: fields.iter().map(|(l, f)| BlockField { label: (*l).into(), form: (*f).into(), ..Default::default() }).collect(),
        ..Default::default()
    };
    vec![
        b("data", "資料集", false, &[("內容", ""), ("數量", ""), ("切分", "")]),
        b("method", "方法", false, &[("模型", ""), ("訓練", ""), ("方程式", "equation")]),
        b("experiments", "實驗對照", true, &[]),
        b("test", "測試集", false, &[("內容", ""), ("數量", "")]),
        b("metrics", "指標", false, &[("主要", ""), ("統計", "")]),
        b("timeline", "時間軸", true, &[]),
        b("notes", "研究筆記", true, &[]),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThoughtRecord {
    pub id: String,
    pub created_at: String,
    pub text: String,
    #[serde(default)]
    pub about: Vec<String>,
    #[serde(default = "default_author_kind")]
    pub author: String,
}

fn default_author_kind() -> String {
    "author".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricColumnSpec {
    pub header: String,
    pub metric_key: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default = "default_decimals")]
    pub decimals: usize,
    #[serde(default = "default_true")]
    pub show_sd: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSpec {
    pub id: String,
    pub caption: String,
    #[serde(default)]
    pub note: String,
    pub exp_ids: Vec<String>,
    pub metric_columns: Vec<MetricColumnSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyBundle {
    pub study: Study,
    pub plans: Vec<PlanVersion>,
    pub experiments: Vec<Experiment>,
    pub timeline: Vec<TimelineRecord>,
    pub thoughts: Vec<ThoughtRecord>,
    pub tables: Vec<TableSpec>,
    #[serde(default)]
    pub blocks: Vec<Block>,
}

// ───────────────────────────── Workbench / IDE / Agent ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    #[serde(default)]
    pub modified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFileStatus {
    pub path: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusReport {
    pub is_repo: bool,
    pub branch: String,
    pub head_sha: String,
    pub dirty: bool,
    pub ahead: usize,
    pub behind: usize,
    pub files: Vec<GitFileStatus>,
    /// True only when `.git` lives directly in the study's own `work_dir` (never a parent repo).
    #[serde(default)]
    pub is_own_repo: bool,
    /// True when the folder falls inside an ancestor git repository rather than owning its own `.git`.
    #[serde(default)]
    pub inside_parent_repo: bool,
    /// Sanitized `origin` remote URL (credentials stripped), if any.
    #[serde(default)]
    pub remote_url: Option<String>,
    /// Verified visibility: `local_only`, `private`, `public`, or `offline`.
    #[serde(default)]
    pub visibility: Option<String>,
    /// Non-empty when L-Lab's single-folder private repo guard blocks version control here.
    #[serde(default)]
    pub guard_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRunRequest {
    pub kind: AgentKind,
    pub host_id: String,
    pub study_id: Option<String>,
    pub work_dir: String,
    pub prompt: String,
    pub safety_mode: AgentSafetyMode,
    #[serde(default)]
    pub include_plan: bool,
    #[serde(default)]
    pub include_data_paths: bool,
    #[serde(default)]
    pub include_prev_delta: bool,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRunResponse {
    pub session_id: String,
    pub kind: AgentKind,
    pub host_id: String,
    pub summary: String,
    pub injected_context: Vec<String>,
    pub stdout: String,
    pub diff_preview: String,
    pub changed_files: Vec<String>,
    pub command_preview: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckSummary {
    pub running_count: usize,
    pub alert_count: usize,
    pub hosts_online: usize,
    pub hosts_total: usize,
    pub active_runs: Vec<DeckRunItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckRunItem {
    pub study_id: String,
    pub study_name: String,
    pub exp_id: String,
    pub exp_title: String,
    pub host_name: String,
    pub latest_metric: String,
    pub anomaly: Option<String>,
}
