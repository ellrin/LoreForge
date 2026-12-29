//! Project bindings (Git repositories & cross-app items) and read-only Git commit rollup.
//!
//! Parallel to [`crate::research`], keeping frozen `types.rs`, `ids.rs`, `error.rs`, and `LoreRead`
//! completely untouched. Works for **any** L-Chron project (not just `kind:research`).
//!
//! Storage split (strictly enforced):
//! - **Logical bindings** (`private/LoreChron/projects/<pid>/bindings.json`):
//!   Portable across machines — contains ONLY logical identifiers (`rb_...`, label, role,
//!   `remote_slug`, `account`, `auto_rollup`, and cross-app `AppBinding` items). Machine-local
//!   absolute paths are forbidden here.
//! - **Machine-local state** (`Application Support/LoreChron/local-bindings.json`):
//!   Maps `repo_id -> { path, last_seen_sha, last_synced_at }` for this computer only.
//!
//! Hard invariants:
//! 1. [`RepoRole::PublicDemo`] is strictly read-only (`can_write() == false`).
//! 2. Within a project, `PrivateWork` and `PublicDemo` bindings cannot share the same
//!    `git_common_dir` (catching both duplicate paths and linked git worktrees).
//! 3. Git scanning (`scan_new_commits`) is strictly read-only (`git rev-parse`, `git log --no-merges`)
//!    and never falls through to a parent git repository such as LoreForge.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::llm::Prompt;
use crate::llm::util::{array_answer, cap_chars, invalid, str_of, tag_list};
use crate::store::{Store, write_atomic};
use crate::types::{Entry, Id, Origin, Project};
use crate::{Error, Result, ids};

/// Prefix for repository binding identifiers (`rb_<ULID>`).
pub const REPO_BINDING_PREFIX: &str = "rb_";
/// LLM task id in `tasks.toml` for summarizing scanned Git commits into concise entries.
pub const GIT_ROLLUP_TASK: &str = crate::llm::task::GIT_ROLLUP;

const FILE: &str = "bindings.json";
const LOCK_MS: u64 = 3000;
const DEFAULT_MAX_COMMITS: usize = 120;
const MAX_PROMPT_COMMITS: usize = 60;
const MAX_PROMPT_SUBJECT_CHARS: usize = 160;
const MAX_ROLLUP_ITEMS: usize = 12;
const MAX_ENTRY_TEXT_CHARS: usize = 240;

fn default_true() -> bool {
    true
}
fn default_version() -> u32 {
    1
}

/// Generate a fresh repository binding id (`rb_...`).
pub fn new_repo_id() -> Id {
    ids::new(REPO_BINDING_PREFIX)
}

/// Validate a repository binding id (`rb_[A-Za-z0-9_]+`, 4..=40 chars).
pub fn valid_repo_id(id: &str) -> bool {
    id.starts_with(REPO_BINDING_PREFIX)
        && (4..=40).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Default machine-local state file (`Application Support/LoreChron/local-bindings.json` on macOS).
pub fn default_local_bindings_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("LoreChron").join("local-bindings.json"))
}

// ── logical & local data types ─────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoRole {
    PrivateWork,
    PublicDemo,
}

impl RepoRole {
    /// Hard invariant: `PublicDemo` is strictly read-only.
    pub fn can_write(self) -> bool {
        matches!(self, RepoRole::PrivateWork)
    }

    pub fn is_read_only(self) -> bool {
        !self.can_write()
    }
}

/// One Git repository bound to a project (logical, portable — no machine-local paths).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoBinding {
    /// Prefixed ULID `rb_...`.
    pub id: Id,
    pub label: String,
    pub role: RepoRole,
    /// Logical remote slug (e.g. `"ellrin/my-private-repo"`), or `None` for pure local `.git`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_slug: Option<String>,
    /// GitHub account login (e.g. `"ellrin"`), never a token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Whether opening L-Chron or clicking「整理」automatically rolls up new commits.
    #[serde(default = "default_true")]
    pub auto_rollup: bool,
}

impl RepoBinding {
    pub fn can_write(&self) -> bool {
        self.role.can_write()
    }
}

/// One cross-app document/item bound to any L-Chron project
/// (`lb` L-Lab, `pc` L-Paper, `sc` L-Slide, `crs` L-Course, `lr` L-Reader, `kb` L-Brain, `lc` L-Council).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppBinding {
    pub app: String,
    pub key: String,
    pub title: String,
    /// Short distinguishing subtitle (e.g. deck slug or date) so identical titles stay clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub url: String,
    pub added: NaiveDate,
}

/// Stored at `private/LoreChron/projects/<pid>/bindings.json` (zero machine-local paths).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBindings {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub repos: Vec<RepoBinding>,
    #[serde(default)]
    pub apps: Vec<AppBinding>,
}

impl Default for ProjectBindings {
    fn default() -> Self {
        Self { version: 1, repos: vec![], apps: vec![] }
    }
}

/// Per-repo machine-local state (never stored in `private/`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRepoState {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
}

/// Stored at `Application Support/LoreChron/local-bindings.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalBindings {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub repos: BTreeMap<Id, LocalRepoState>,
}

impl Default for LocalBindings {
    fn default() -> Self {
        Self { version: 1, repos: BTreeMap::new() }
    }
}

/// Joined view of one repo binding with this machine's local state (for API/UI responses).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoBindingView {
    #[serde(flatten)]
    pub binding: RepoBinding,
    pub can_write: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalRepoState>,
}

/// Joined view of a project's logical bindings plus this machine's local repo paths/cursors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBindingsView {
    pub project_id: Id,
    pub repos: Vec<RepoBindingView>,
    pub apps: Vec<AppBinding>,
}

// ── validation & read-only git helpers ─────────────────────────────────────

fn looks_like_local_path(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if t.starts_with('/')
        || t.starts_with("~/")
        || t.starts_with("\\\\")
        || lower.starts_with("file://")
        || t.contains('\\')
    {
        return true;
    }
    // Windows drive letter (e.g. C:/...)
    let bytes = t.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    false
}

fn validate_repo_binding(b: &RepoBinding) -> Result<()> {
    if !valid_repo_id(&b.id) {
        return Err(Error::Invalid(format!("repo 綁定編號格式不對：{}", b.id)));
    }
    let label = b.label.trim();
    if label.is_empty() {
        return Err(Error::Invalid("repo 綁定必須有名稱".into()));
    }
    if looks_like_local_path(label) {
        return Err(Error::Invalid("bindings.json 不可儲存本機絕對路徑（label）".into()));
    }
    if let Some(slug) = b.remote_slug.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if looks_like_local_path(slug) || slug.contains("://") {
            return Err(Error::Invalid(format!("remote_slug 只能放邏輯名稱（owner/repo），不可含本機路徑或完整網址：{slug}")));
        }
    }
    if let Some(acct) = b.account.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if looks_like_local_path(acct) || acct.chars().any(char::is_whitespace) {
            return Err(Error::Invalid(format!("GitHub 帳號格式不對：{acct}")));
        }
    }
    Ok(())
}

fn validate_app_binding(a: &AppBinding) -> Result<()> {
    if a.app.trim().is_empty() || a.key.trim().is_empty() {
        return Err(Error::Invalid("App 綁定必須包含 app 與 key".into()));
    }
    if a.title.trim().is_empty() {
        return Err(Error::Invalid("App 綁定必須包含標題".into()));
    }
    Ok(())
}

fn clean_git_cmd(dir: &Path) -> Command {
    let mut c = Command::new("git");
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        c.env_remove(k);
    }
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .arg("-C")
        .arg(dir);
    c
}

fn canonical_or_self(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Canonical `git rev-parse --git-common-dir` ONLY if `dir` is itself the top-level worktree of
/// its own repository (never matching an enclosing parent repo like LoreForge).
pub fn git_common_dir_of(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let top_out = clean_git_cmd(dir).args(["rev-parse", "--show-toplevel"]).output().ok()?;
    if !top_out.status.success() {
        return None;
    }
    let top = String::from_utf8_lossy(&top_out.stdout).trim().to_string();
    if top.is_empty() || canonical_or_self(Path::new(&top)) != canonical_or_self(dir) {
        return None;
    }
    let common_out = clean_git_cmd(dir).args(["rev-parse", "--git-common-dir"]).output().ok()?;
    if !common_out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&common_out.stdout).trim().to_string();
    if raw.is_empty() {
        return None;
    }
    let p = PathBuf::from(&raw);
    let resolved = if p.is_absolute() { p } else { dir.join(p) };
    Some(canonical_or_self(&resolved))
}

fn check_role_disjoint(repos: &[RepoBinding], local_paths: &BTreeMap<Id, PathBuf>) -> Result<()> {
    let mut private_commons: Vec<(String, PathBuf)> = Vec::new();
    let mut public_commons: Vec<(String, PathBuf)> = Vec::new();

    for r in repos {
        let Some(path) = local_paths.get(&r.id) else {
            continue;
        };
        if !path.exists() {
            continue;
        }
        let common = git_common_dir_of(path).ok_or_else(|| {
            Error::Invalid(format!(
                "「{}」的本機路徑不是獨立的 Git repository（不可退回上層資料夾）",
                r.label
            ))
        })?;
        match r.role {
            RepoRole::PrivateWork => private_commons.push((r.label.clone(), common)),
            RepoRole::PublicDemo => public_commons.push((r.label.clone(), common)),
        }
    }

    for (priv_label, priv_common) in &private_commons {
        for (pub_label, pub_common) in &public_commons {
            if priv_common == pub_common {
                return Err(Error::Invalid(format!(
                    "私人工作 repo「{priv_label}」與公開展示 repo「{pub_label}」不可共用同一個 Git repository（git_common_dir 相同）"
                )));
            }
        }
    }
    Ok(())
}

// ── Bindings store ─────────────────────────────────────────────────────────

/// Shared bindings manager for one L-Chron data directory and one machine-local state file.
pub struct Bindings {
    store: Store,
    local_path: PathBuf,
}

impl Bindings {
    /// Open using `home` (`private/LoreChron`) and the OS `Application Support/LoreChron/local-bindings.json`.
    pub fn open(home: &lore_home::Home) -> Option<Bindings> {
        let data = crate::research::data_dir(home)?;
        let local = default_local_bindings_path()?;
        Bindings::at(&data, local).ok()
    }

    /// Open with explicit directories (used by servers with `state.cache` and by offline tests).
    pub fn at(data_root: &Path, local_path: impl Into<PathBuf>) -> Result<Bindings> {
        Ok(Bindings {
            store: Store::open(data_root)?,
            local_path: local_path.into(),
        })
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn local_path(&self) -> &Path {
        &self.local_path
    }

    fn path(&self, pid: &str) -> Result<PathBuf> {
        if !ids::valid(pid) {
            return Err(Error::Invalid(format!("專案編號不對：{pid}")));
        }
        Ok(self.store.root().join("projects").join(pid).join(FILE))
    }

    fn read_logical(&self, pid: &str) -> Result<ProjectBindings> {
        let path = self.path(pid)?;
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| Error::Format {
                file: path.display().to_string(),
                message: e.to_string(),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ProjectBindings::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn write_logical(&self, pid: &str, b: &ProjectBindings) -> Result<()> {
        let mut s = serde_json::to_string_pretty(b).map_err(|e| Error::Invalid(e.to_string()))?;
        s.push('\n');
        write_atomic(&self.path(pid)?, s.as_bytes())
    }

    /// Read machine-local repo paths & scan cursors (`Application Support/LoreChron/local-bindings.json`).
    pub fn read_local(&self) -> Result<LocalBindings> {
        match std::fs::read_to_string(&self.local_path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| Error::Format {
                file: self.local_path.display().to_string(),
                message: e.to_string(),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LocalBindings::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn write_local(&self, local: &LocalBindings) -> Result<()> {
        let mut s = serde_json::to_string_pretty(local).map_err(|e| Error::Invalid(e.to_string()))?;
        s.push('\n');
        write_atomic(&self.local_path, s.as_bytes())
    }

    /// Logical bindings of project `pid` (returns empty default if `bindings.json` does not exist yet).
    pub fn get(&self, pid: &str) -> Result<ProjectBindings> {
        self.store.project(pid)?;
        self.read_logical(pid)
    }

    /// Joined view of logical bindings + this machine's local paths/cursors for `pid`.
    pub fn view(&self, pid: &str) -> Result<ProjectBindingsView> {
        let logical = self.get(pid)?;
        let local = self.read_local()?;
        let repos = logical
            .repos
            .into_iter()
            .map(|binding| {
                let can_write = binding.can_write();
                let loc = local.repos.get(&binding.id).cloned();
                RepoBindingView { binding, can_write, local: loc }
            })
            .collect();
        Ok(ProjectBindingsView {
            project_id: pid.to_string(),
            repos,
            apps: logical.apps,
        })
    }

    /// Verify that no `PrivateWork` and `PublicDemo` repo in `pid` share a `git_common_dir`.
    pub fn check_role_isolation(&self, pid: &str) -> Result<()> {
        let logical = self.get(pid)?;
        let local = self.read_local()?;
        let paths: BTreeMap<Id, PathBuf> = local
            .repos
            .into_iter()
            .map(|(k, v)| (k, v.path))
            .collect();
        check_role_disjoint(&logical.repos, &paths)
    }

    /// Add or update a Git repo binding on project `pid`, optionally recording its machine-local path.
    /// Generates a new `rb_...` id if `binding.id` is empty.
    pub fn upsert_repo(&self, pid: &str, mut binding: RepoBinding, local_path: Option<&Path>) -> Result<RepoBinding> {
        if binding.id.trim().is_empty() {
            binding.id = new_repo_id();
        }
        binding.label = binding.label.trim().to_string();
        binding.remote_slug = binding.remote_slug.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        binding.account = binding.account.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        validate_repo_binding(&binding)?;

        if let Some(p) = local_path {
            if git_common_dir_of(p).is_none() {
                return Err(Error::Invalid(
                    "指定的本機資料夾不是獨立的 Git repository（不允許退回上層資料夾）".into(),
                ));
            }
        }

        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;
        let mut logical = self.read_logical(pid)?;
        let mut local = self.read_local()?;

        match logical.repos.iter_mut().find(|r| r.id == binding.id) {
            Some(existing) => *existing = binding.clone(),
            None => logical.repos.push(binding.clone()),
        }

        let mut candidate_paths: BTreeMap<Id, PathBuf> = local
            .repos
            .iter()
            .map(|(k, v)| (k.clone(), v.path.clone()))
            .collect();
        if let Some(p) = local_path {
            candidate_paths.insert(binding.id.clone(), canonical_or_self(p));
        }

        // Enforce PrivateWork vs PublicDemo git_common_dir disjointness before persisting anything.
        check_role_disjoint(&logical.repos, &candidate_paths)?;

        self.write_logical(pid, &logical)?;

        if let Some(p) = local_path {
            let canon = canonical_or_self(p);
            let entry = local.repos.entry(binding.id.clone()).or_default();
            if entry.path != canon {
                entry.path = canon;
                entry.last_seen_sha = None;
                entry.last_synced_at = None;
            }
            self.write_local(&local)?;
        }

        Ok(binding)
    }

    /// Update the machine-local checkout path of an existing repo binding on `pid`.
    pub fn set_local_repo_path(&self, pid: &str, repo_id: &str, path: &Path) -> Result<LocalRepoState> {
        if !valid_repo_id(repo_id) {
            return Err(Error::Invalid(format!("repo 綁定編號不對：{repo_id}")));
        }
        if git_common_dir_of(path).is_none() {
            return Err(Error::Invalid(
                "指定的本機資料夾不是獨立的 Git repository（不允許退回上層資料夾）".into(),
            ));
        }

        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;
        let logical = self.read_logical(pid)?;
        if !logical.repos.iter().any(|r| r.id == repo_id) {
            return Err(Error::NotFound(format!("repo 綁定 {repo_id}")));
        }

        let mut local = self.read_local()?;
        let canon = canonical_or_self(path);
        let mut candidate_paths: BTreeMap<Id, PathBuf> = local
            .repos
            .iter()
            .map(|(k, v)| (k.clone(), v.path.clone()))
            .collect();
        candidate_paths.insert(repo_id.to_string(), canon.clone());
        check_role_disjoint(&logical.repos, &candidate_paths)?;

        let state = local.repos.entry(repo_id.to_string()).or_default();
        if state.path != canon {
            state.path = canon;
            state.last_seen_sha = None;
            state.last_synced_at = None;
        }
        let out = state.clone();
        self.write_local(&local)?;
        Ok(out)
    }

    /// Remove a Git repo binding from `pid` (and clear its machine-local state).
    pub fn remove_repo(&self, pid: &str, repo_id: &str) -> Result<bool> {
        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;
        let mut logical = self.read_logical(pid)?;
        let before = logical.repos.len();
        logical.repos.retain(|r| r.id != repo_id);
        let removed = logical.repos.len() != before;
        if removed {
            self.write_logical(pid, &logical)?;
            let mut local = self.read_local()?;
            if local.repos.remove(repo_id).is_some() {
                self.write_local(&local)?;
            }
        }
        Ok(removed)
    }

    /// Atomically replace all repo & app bindings of project `pid` (used by `PUT /api/projects/{pid}/bindings`).
    /// Preserves `last_seen_sha` / `last_synced_at` for retained repo ids whose local path did not change.
    pub fn replace_bindings(
        &self,
        pid: &str,
        repos: Vec<(RepoBinding, Option<PathBuf>)>,
        apps: Vec<AppBinding>,
    ) -> Result<ProjectBindingsView> {
        let mut clean_repos = Vec::with_capacity(repos.len());
        let mut incoming_paths: BTreeMap<Id, PathBuf> = BTreeMap::new();
        let mut seen_ids = HashSet::new();

        for (mut r, loc_opt) in repos {
            if r.id.trim().is_empty() {
                r.id = new_repo_id();
            }
            r.label = r.label.trim().to_string();
            r.remote_slug = r.remote_slug.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            r.account = r.account.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            validate_repo_binding(&r)?;
            if !seen_ids.insert(r.id.clone()) {
                return Err(Error::Invalid(format!("repo 綁定編號重複：{}", r.id)));
            }
            if let Some(p) = loc_opt {
                if git_common_dir_of(&p).is_none() {
                    return Err(Error::Invalid(format!(
                        "「{}」的本機資料夾不是獨立的 Git repository",
                        r.label
                    )));
                }
                incoming_paths.insert(r.id.clone(), canonical_or_self(&p));
            }
            clean_repos.push(r);
        }

        let mut clean_apps: Vec<AppBinding> = Vec::with_capacity(apps.len());
        for mut a in apps {
            a.app = a.app.trim().to_string();
            a.key = a.key.trim().to_string();
            a.title = a.title.trim().to_string();
            a.subtitle = a.subtitle.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            a.url = a.url.trim().to_string();
            validate_app_binding(&a)?;
            if let Some(slot) = clean_apps.iter_mut().find(|x| x.app == a.app && x.key == a.key) {
                *slot = a;
            } else {
                clean_apps.push(a);
            }
        }

        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;
        let prev_logical = self.read_logical(pid)?;
        let mut local = self.read_local()?;

        // Candidate local paths = existing local paths for retained repos overlaid with incoming paths.
        let mut candidate_paths: BTreeMap<Id, PathBuf> = BTreeMap::new();
        for r in &clean_repos {
            if let Some(p) = incoming_paths.get(&r.id) {
                candidate_paths.insert(r.id.clone(), p.clone());
            } else if let Some(prev_loc) = local.repos.get(&r.id) {
                candidate_paths.insert(r.id.clone(), prev_loc.path.clone());
            }
        }
        check_role_disjoint(&clean_repos, &candidate_paths)?;

        let new_logical = ProjectBindings {
            version: 1,
            repos: clean_repos,
            apps: clean_apps,
        };
        self.write_logical(pid, &new_logical)?;

        // Update machine-local state: remove dropped repo ids belonging to this project, update new/changed paths.
        let new_ids: HashSet<&str> = new_logical.repos.iter().map(|r| r.id.as_str()).collect();
        let mut local_dirty = false;
        for old in &prev_logical.repos {
            if !new_ids.contains(old.id.as_str()) && local.repos.remove(&old.id).is_some() {
                local_dirty = true;
            }
        }
        for (rid, canon) in incoming_paths {
            let entry = local.repos.entry(rid).or_default();
            if entry.path != canon {
                entry.path = canon;
                entry.last_seen_sha = None;
                entry.last_synced_at = None;
                local_dirty = true;
            }
        }
        if local_dirty {
            self.write_local(&local)?;
        }

        let repos_view = new_logical
            .repos
            .into_iter()
            .map(|binding| {
                let can_write = binding.can_write();
                let loc = local.repos.get(&binding.id).cloned();
                RepoBindingView { binding, can_write, local: loc }
            })
            .collect();
        Ok(ProjectBindingsView {
            project_id: pid.to_string(),
            repos: repos_view,
            apps: new_logical.apps,
        })
    }

    /// Bind an app item (`L-Lab`, `L-Paper`, `L-Slide`, `L-Course`, `L-Reader`, `L-Brain`, `L-Council`)
    /// to ANY L-Chron project. Replaces an existing binding with the same `(app, key)`, preserving `added`.
    pub fn upsert_app(&self, pid: &str, mut binding: AppBinding) -> Result<AppBinding> {
        binding.app = binding.app.trim().to_string();
        binding.key = binding.key.trim().to_string();
        binding.title = binding.title.trim().to_string();
        binding.subtitle = binding.subtitle.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        binding.url = binding.url.trim().to_string();
        validate_app_binding(&binding)?;

        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;
        let mut logical = self.read_logical(pid)?;
        match logical.apps.iter_mut().find(|a| a.app == binding.app && a.key == binding.key) {
            Some(existing) => {
                binding.added = existing.added;
                *existing = binding.clone();
            }
            None => logical.apps.push(binding.clone()),
        }
        self.write_logical(pid, &logical)?;
        Ok(binding)
    }

    /// Remove an app item binding from project `pid`.
    pub fn remove_app(&self, pid: &str, app: &str, key: &str) -> Result<bool> {
        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;
        let mut logical = self.read_logical(pid)?;
        let before = logical.apps.len();
        logical.apps.retain(|a| !(a.app == app && a.key == key));
        let removed = logical.apps.len() != before;
        if removed {
            self.write_logical(pid, &logical)?;
        }
        Ok(removed)
    }

    /// All non-archived projects bound to `(app, key)` in `bindings.json`.
    pub fn projects_for_app(&self, app: &str, key: &str) -> Result<Vec<Project>> {
        let mut out = Vec::new();
        for p in self.store.projects()? {
            if p.archived {
                continue;
            }
            let b = self.read_logical(&p.id)?;
            if b.apps.iter().any(|a| a.app == app && a.key == key) {
                out.push(p);
            }
        }
        Ok(out)
    }

    /// All non-archived projects along with their joined bindings view.
    pub fn list_projects_with_bindings(&self) -> Result<Vec<(Project, ProjectBindingsView)>> {
        let local = self.read_local()?;
        let mut out = Vec::new();
        for p in self.store.projects()? {
            if p.archived {
                continue;
            }
            let logical = self.read_logical(&p.id)?;
            let repos = logical
                .repos
                .into_iter()
                .map(|binding| {
                    let can_write = binding.can_write();
                    let loc = local.repos.get(&binding.id).cloned();
                    RepoBindingView { binding, can_write, local: loc }
                })
                .collect();
            let view = ProjectBindingsView {
                project_id: p.id.clone(),
                repos,
                apps: logical.apps,
            };
            out.push((p, view));
        }
        Ok(out)
    }

    /// Record a concise cross-app progress entry (`Origin::App`) on ANY project via `Store::lock`.
    /// Idempotent per `(date, text, refs)`: repeating the same report on the same day returns the existing entry.
    pub fn report_app_progress(
        &self,
        pid: &str,
        app: &str,
        text: &str,
        refs: Vec<String>,
        tags: Vec<String>,
        date: NaiveDate,
    ) -> Result<Entry> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid("進度紀錄內容不可為空".into()));
        }
        let mut clean_tags: Vec<String> = Vec::new();
        for t in tags {
            let t = t.trim();
            if !t.is_empty() && !clean_tags.iter().any(|x| x == t) {
                clean_tags.push(t.to_string());
            }
        }
        let app_tag = app.trim();
        if !app_tag.is_empty() && !clean_tags.iter().any(|x| x == app_tag) {
            clean_tags.push(app_tag.to_string());
        }

        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;
        let existing = self.store.entries(pid, date, date)?;
        if let Some(found) = existing.into_iter().find(|e| e.text == text && e.refs == refs) {
            return Ok(found);
        }
        let entry = Entry {
            id: ids::new(ids::ENTRY),
            date,
            time: None,
            text: cap_chars(text, MAX_ENTRY_TEXT_CHARS),
            tags: clean_tags,
            refs,
            milestone: None,
            values: BTreeMap::new(),
            origin: Origin::App,
        };
        self.store.put_entry(pid, &entry)?;
        Ok(entry)
    }

    /// Write concise rollup items directly as `Entry` items (`Origin::App`,
    /// `refs: ["git:<repo_id>:<from>..<to>"]`) via `Store::lock`, idempotently, and advance
    /// `last_seen_sha` / `last_synced_at` in `local-bindings.json`.
    pub fn apply_rollup(
        &self,
        pid: &str,
        scan: &CommitScan,
        items: &[RollupItem],
        synced_at: &str,
    ) -> Result<RollupApplied> {
        let _lock = self.store.lock(LOCK_MS)?;
        self.store.project(pid)?;

        let default_range = scan_range_label(scan);
        // Snapshot pre-existing git refs per date so:
        // 1) Multiple items from the SAME rollup call on the same date all get written.
        // 2) Re-running rollup for the same `git:<repo_id>:<from>..<to>` range is strictly
        //    idempotent even if LLM wording differs on retry.
        let mut pre_existing_refs: HashSet<String> = HashSet::new();
        let mut checked_dates: HashSet<NaiveDate> = HashSet::new();
        for item in items {
            if checked_dates.insert(item.date) {
                for e in self.store.entries(pid, item.date, item.date)? {
                    for r in e.refs {
                        if r.starts_with(&format!("git:{}:", scan.repo_id)) {
                            pre_existing_refs.insert(r);
                        }
                    }
                }
            }
        }

        let mut created = Vec::new();
        let mut skipped_existing = 0usize;

        for item in items {
            let text = cap_chars(&item.text, MAX_ENTRY_TEXT_CHARS);
            if text.is_empty() {
                continue;
            }
            let range = item
                .range
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| default_range.clone());
            let git_ref = format!("git:{}:{range}", scan.repo_id);

            if pre_existing_refs.contains(&git_ref) {
                skipped_existing += 1;
                continue;
            }

            let mut tags = Vec::new();
            for t in &item.tags {
                let t = t.trim();
                if !t.is_empty() && !tags.iter().any(|x| x == t) {
                    tags.push(t.to_string());
                }
            }
            if tags.is_empty() {
                tags.push("git".into());
            }

            let entry = Entry {
                id: ids::new(ids::ENTRY),
                date: item.date,
                time: None,
                text,
                tags,
                refs: vec![git_ref],
                milestone: None,
                values: BTreeMap::new(),
                origin: Origin::App,
            };
            self.store.put_entry(pid, &entry)?;
            created.push(entry);
        }

        // Advance machine-local cursor to scan.head_sha (even when all commits were noise).
        let mut advanced_to = None;
        if let Some(head) = scan.head_sha.as_deref().filter(|s| !s.is_empty()) {
            let mut local = self.read_local()?;
            if let Some(state) = local.repos.get_mut(&scan.repo_id) {
                state.last_seen_sha = Some(head.to_string());
                if !synced_at.trim().is_empty() {
                    state.last_synced_at = Some(synced_at.trim().to_string());
                }
                self.write_local(&local)?;
                advanced_to = Some(head.to_string());
            }
        }

        Ok(RollupApplied {
            project_id: pid.to_string(),
            repo_id: scan.repo_id.clone(),
            created,
            skipped_existing,
            advanced_to,
        })
    }
}

// ── Read-only local Git commit scanner & rollup ────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedCommit {
    pub sha: String,
    pub short_sha: String,
    pub date: NaiveDate,
    pub subject: String,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitGroup {
    pub date: NaiveDate,
    pub theme: String,
    pub commits: Vec<ScannedCommit>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitScan {
    pub repo_id: Id,
    pub repo_label: String,
    pub from_sha: Option<String>,
    pub head_sha: Option<String>,
    pub commits: Vec<ScannedCommit>,
    pub groups: Vec<CommitGroup>,
    pub filtered_out: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollupItem {
    pub date: NaiveDate,
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollupAsk {
    pub project_name: String,
    pub repo_id: Id,
    pub repo_label: String,
    pub scan: CommitScan,
    #[serde(default)]
    pub known_tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RollupApplied {
    pub project_id: Id,
    pub repo_id: Id,
    pub created: Vec<Entry>,
    pub skipped_existing: usize,
    pub advanced_to: Option<String>,
}

/// True when a commit subject is low-signal sync/merge noise that should be excluded from rollup.
pub fn is_noise_commit(subject: &str) -> bool {
    let s = subject.trim();
    if s.is_empty() {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("merge branch ")
        || lower.starts_with("merge pull request ")
        || lower.starts_with("merge remote-tracking branch ")
        || lower.starts_with("merge tag ")
    {
        return true;
    }
    // `Sync: update N files` / `Sync: update 1 file` / `auto-sync` noise.
    if lower.starts_with("sync:") && (lower.contains("update ") && lower.contains("file")) {
        return true;
    }
    if lower == "sync" || lower == "auto-sync" || lower == "autosync" || lower == "wip" || lower == "update workspace" {
        return true;
    }
    false
}

fn infer_theme(subject: &str, files: &[String]) -> String {
    // 1. Conventional commit scope: `feat(auth): ...` -> `auth`.
    if let Some((prefix, _)) = subject.split_once(':') {
        if let Some(open) = prefix.find('(') {
            if let Some(close) = prefix[open + 1..].find(')') {
                let scope = prefix[open + 1..open + 1 + close].trim();
                if !scope.is_empty() && scope.len() <= 32 {
                    return scope.to_string();
                }
            }
        }
    }
    // 2. Most frequent top-level folder among changed files.
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for f in files {
        let mut parts = f.split('/').filter(|p| !p.is_empty());
        if let Some(first) = parts.next() {
            let bucket = if parts.next().is_some() { first } else { "根目錄" };
            *counts.entry(bucket).or_insert(0) += 1;
        }
    }
    if let Some((best, _)) = counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0))) {
        return best.to_string();
    }
    "一般".to_string()
}

fn short_sha_str(sha: &str) -> &str {
    let n = sha.len().min(7);
    &sha[..n]
}

fn scan_range_label(scan: &CommitScan) -> String {
    let to = scan
        .head_sha
        .as_deref()
        .map(short_sha_str)
        .or_else(|| scan.commits.last().map(|c| c.short_sha.as_str()))
        .unwrap_or("head");
    let from = scan
        .from_sha
        .as_deref()
        .map(short_sha_str)
        .unwrap_or("init");
    format!("{from}..{to}")
}

/// Strictly read-only scan of new non-merge, non-noise commits in `repo_dir` (`<last_seen>..HEAD`).
/// Works identically for `PrivateWork` and `PublicDemo` repos without ever writing to the repo.
pub fn scan_new_commits(
    repo_id: &str,
    repo_label: &str,
    repo_dir: &Path,
    last_seen_sha: Option<&str>,
    max_commits: usize,
) -> Result<CommitScan> {
    if git_common_dir_of(repo_dir).is_none() {
        return Err(Error::Invalid(format!(
            "「{repo_label}」不是獨立的 Git repository，略過掃描"
        )));
    }

    let head_out = clean_git_cmd(repo_dir)
        .args(["rev-parse", "--verify", "-q", "HEAD"])
        .output()?;
    if !head_out.status.success() {
        return Ok(CommitScan {
            repo_id: repo_id.to_string(),
            repo_label: repo_label.to_string(),
            from_sha: last_seen_sha.map(str::to_string),
            head_sha: None,
            commits: vec![],
            groups: vec![],
            filtered_out: 0,
        });
    }
    let head_sha = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
    let last_clean = last_seen_sha.map(str::trim).filter(|s| !s.is_empty());

    if last_clean == Some(head_sha.as_str()) {
        return Ok(CommitScan {
            repo_id: repo_id.to_string(),
            repo_label: repo_label.to_string(),
            from_sha: Some(head_sha.clone()),
            head_sha: Some(head_sha),
            commits: vec![],
            groups: vec![],
            filtered_out: 0,
        });
    }

    // Check whether `last_seen_sha` still exists in the repo (handles force-push/rebase safely).
    let usable_from = match last_clean {
        Some(sha) => {
            let exists = clean_git_cmd(repo_dir)
                .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            exists.then(|| sha.to_string())
        }
        None => None,
    };

    let range_arg = match &usable_from {
        Some(from) => format!("{from}..HEAD"),
        None => "HEAD".to_string(),
    };
    let limit = if max_commits == 0 { DEFAULT_MAX_COMMITS } else { max_commits };
    let limit_arg = format!("--max-count={limit}");

    let log_out = clean_git_cmd(repo_dir)
        .args([
            "log",
            "--no-merges",
            "--reverse",
            &limit_arg,
            "--name-only",
            "--format=%x1e%H%x1f%h%x1f%cs%x1f%s",
            &range_arg,
        ])
        .output()?;

    if !log_out.status.success() {
        let stderr = String::from_utf8_lossy(&log_out.stderr).trim().to_string();
        return Err(Error::Invalid(format!("讀取 git log 失敗：{stderr}")));
    }

    let stdout = String::from_utf8_lossy(&log_out.stdout);
    let mut commits = Vec::new();
    let mut filtered_out = 0usize;

    for record in stdout.split('\x1e') {
        let rec = record.trim();
        if rec.is_empty() {
            continue;
        }
        let mut lines = rec.lines();
        let Some(header) = lines.next() else { continue };
        let mut cols = header.splitn(4, '\x1f');
        let (Some(sha), Some(short_sha), Some(date_s), Some(subject)) =
            (cols.next(), cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if is_noise_commit(subject) {
            filtered_out += 1;
            continue;
        }
        let Ok(date) = NaiveDate::parse_from_str(date_s.trim(), "%Y-%m-%d") else {
            continue;
        };
        let files: Vec<String> = lines
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        commits.push(ScannedCommit {
            sha: sha.trim().to_string(),
            short_sha: short_sha.trim().to_string(),
            date,
            subject: subject.trim().to_string(),
            files,
        });
    }

    let mut grouped: BTreeMap<(NaiveDate, String), Vec<ScannedCommit>> = BTreeMap::new();
    for c in &commits {
        let theme = infer_theme(&c.subject, &c.files);
        grouped.entry((c.date, theme)).or_default().push(c.clone());
    }
    let groups = grouped
        .into_iter()
        .map(|((date, theme), commits)| CommitGroup { date, theme, commits })
        .collect();

    Ok(CommitScan {
        repo_id: repo_id.to_string(),
        repo_label: repo_label.to_string(),
        from_sha: usable_from,
        head_sha: Some(head_sha),
        commits,
        groups,
        filtered_out,
    })
}

/// Deterministic offline fallback summarization (no LLM needed): turns grouped commits into
/// concise Traditional Chinese progress entries.
pub fn deterministic_rollup(scan: &CommitScan) -> Vec<RollupItem> {
    if scan.groups.is_empty() {
        return vec![];
    }
    let range = scan_range_label(scan);
    let mut out = Vec::new();
    for g in &scan.groups {
        let mut subjects: Vec<&str> = Vec::new();
        for c in &g.commits {
            let s = c.subject.trim();
            if !s.is_empty() && !subjects.contains(&s) {
                subjects.push(s);
            }
        }
        if subjects.is_empty() {
            continue;
        }
        let summary = if subjects.len() <= 2 {
            subjects.join("；")
        } else {
            format!("{}；{}（等 {} 筆提交）", subjects[0], subjects[1], g.commits.len())
        };
        let prefix = if g.theme == "一般" || g.theme == "根目錄" {
            format!("【{}】", scan.repo_label)
        } else {
            format!("【{}·{}】", scan.repo_label, g.theme)
        };
        let text = cap_chars(&format!("{prefix}{summary}"), MAX_ENTRY_TEXT_CHARS);
        let mut tags = vec!["git".to_string()];
        if g.theme != "一般" && g.theme != "根目錄" {
            tags.push(g.theme.clone());
        }
        out.push(RollupItem {
            date: g.date,
            text,
            tags,
            range: Some(range.clone()),
        });
    }
    out
}

/// Build the `ch-git-rollup` LLM prompt to distill scanned commits into 1–5 concise Traditional Chinese entries.
pub fn rollup_prompt(ask: &RollupAsk) -> Prompt {
    let system = "\
你是研究與開發進度整理助手。將 Git commit 清單濃縮成精簡的繁體中文（台灣用語）進度條目，寫入 L-Chron 時間軸。\n\
規則：\n\
1. 盡量精簡：同一天或同一主題的多筆瑣碎提交合併成 1 條（總共最多 5 條）。\n\
2. 每條 1 句短話，說清楚完成了什麼（不要貼 commit hash、不要列長檔名、不要廢話）。\n\
3. 只輸出 JSON 物件 `{\"items\": [{\"date\": \"YYYY-MM-DD\", \"text\": \"...\", \"tags\": [\"...\"]}]}`，日期必須取自提供的提交日期。";

    let mut lines = Vec::new();
    let mut shown = 0usize;
    for g in &ask.scan.groups {
        if shown >= MAX_PROMPT_COMMITS {
            break;
        }
        lines.push(format!("### {} · {}", g.date, g.theme));
        for c in &g.commits {
            if shown >= MAX_PROMPT_COMMITS {
                break;
            }
            let subj = cap_chars(&c.subject, MAX_PROMPT_SUBJECT_CHARS);
            let files: Vec<&str> = c.files.iter().map(String::as_str).take(5).collect();
            if files.is_empty() {
                lines.push(format!("- {subj}"));
            } else {
                lines.push(format!("- {subj}（{}）", files.join(", ")));
            }
            shown += 1;
        }
    }

    let user = format!(
        "專案：{}\nRepository：{}\n可用標籤：{}\n\n待整理提交：\n{}",
        cap_chars(&ask.project_name, 80),
        cap_chars(&ask.repo_label, 80),
        tag_list(&ask.known_tags),
        lines.join("\n")
    );

    let schema = json!({
        "type": "object",
        "required": ["items"],
        "properties": {
            "items": {
                "type": "array",
                "maxItems": MAX_ROLLUP_ITEMS,
                "items": {
                    "type": "object",
                    "required": ["date", "text"],
                    "properties": {
                        "date": { "type": "string", "description": "YYYY-MM-DD" },
                        "text": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } }
                    }
                }
            }
        }
    });

    Prompt {
        system: system.into(),
        user,
        schema: Some(schema),
    }
}

/// Parse the model's `ch-git-rollup` answer into validated [`RollupItem`]s.
/// Returns `Err` if malformed so the caller can cleanly fall back to [`deterministic_rollup`].
pub fn rollup_parse(answer: &str, scan: &CommitScan) -> Result<Vec<RollupItem>> {
    let raw = array_answer(answer, &["items", "entries"], GIT_ROLLUP_TASK)?;
    let range = scan_range_label(scan);
    let mut out = Vec::new();
    for item in raw.into_iter().take(MAX_ROLLUP_ITEMS) {
        let Some(date_s) = str_of(&item, "date") else {
            return Err(invalid("ch-git-rollup：條目缺少 date"));
        };
        let date = NaiveDate::parse_from_str(date_s, "%Y-%m-%d")
            .map_err(|_| invalid(format!("ch-git-rollup：日期格式不對（{date_s}）")))?;
        let Some(text) = str_of(&item, "text") else {
            return Err(invalid("ch-git-rollup：條目缺少 text"));
        };
        let tags: Vec<String> = item
            .get("tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| cap_chars(s, 32))
                    .filter(|s| !s.is_empty())
                    .take(6)
                    .collect()
            })
            .unwrap_or_default();
        out.push(RollupItem {
            date,
            text: cap_chars(text, MAX_ENTRY_TEXT_CHARS),
            tags,
            range: Some(range.clone()),
        });
    }
    if out.is_empty() && !scan.commits.is_empty() {
        return Err(invalid("ch-git-rollup：模型回傳空清單"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str], date: Option<&str>) {
        let mut c = clean_git_cmd(dir);
        c.args(["-c", "user.name=ellrin", "-c", "user.email=ellrin@example.com", "-c", "commit.gpgsign=false"]);
        if let Some(d) = date {
            c.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
        }
        let out = c.args(args).output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn make_project(store: &Store, name: &str) -> Project {
        let p = Project {
            id: ids::new(ids::PROJECT),
            name: name.into(),
            description: String::new(),
            tags: vec![], // intentionally NOT kind:research
            created: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            archived: false,
            order: 0,
            anchors: vec![],
            layout: None,
            starter: None,
            intake: None,
        };
        store.put_project(&p).unwrap();
        p
    }

    #[test]
    fn logical_bindings_never_store_local_paths_and_enforce_role_isolation() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("private/LoreChron");
        let local_file = t.path().join("app-support/LoreChron/local-bindings.json");
        let b = Bindings::at(&data, &local_file).unwrap();
        let proj = make_project(b.store(), "個人專案（非研究）");

        // Reject machine-local paths in logical fields.
        let bad = RepoBinding {
            id: String::new(),
            label: "我的專案".into(),
            role: RepoRole::PrivateWork,
            remote_slug: Some("/Users/ellrin/secret".into()),
            account: Some("ellrin".into()),
            auto_rollup: true,
        };
        assert!(b.upsert_repo(&proj.id, bad, None).is_err());

        // PublicDemo is strictly read-only.
        assert!(RepoRole::PrivateWork.can_write());
        assert!(!RepoRole::PublicDemo.can_write());
        assert!(RepoRole::PublicDemo.is_read_only());

        // Create two independent repos + one linked worktree of repo_a.
        let repo_a = t.path().join("repo-private");
        let repo_b = t.path().join("repo-public");
        std::fs::create_dir_all(&repo_a).unwrap();
        std::fs::create_dir_all(&repo_b).unwrap();
        git(&repo_a, &["init", "-q", "-b", "main"], None);
        std::fs::write(repo_a.join("a.txt"), "a\n").unwrap();
        git(&repo_a, &["add", "-A"], None);
        git(&repo_a, &["commit", "-q", "-m", "init a"], Some("2026-12-20T10:00:00+08:00"));

        let wt_a = t.path().join("repo-private-wt");
        git(&repo_a, &["worktree", "add", "-q", "-b", "demo", wt_a.to_str().unwrap()], None);

        git(&repo_b, &["init", "-q", "-b", "main"], None);

        // Bind PrivateWork to repo_a.
        let priv_rb = b
            .upsert_repo(
                &proj.id,
                RepoBinding {
                    id: String::new(),
                    label: "實驗程式".into(),
                    role: RepoRole::PrivateWork,
                    remote_slug: Some("ellrin/exp-private".into()),
                    account: Some("ellrin".into()),
                    auto_rollup: true,
                },
                Some(&repo_a),
            )
            .unwrap();
        assert!(valid_repo_id(&priv_rb.id));

        // Attempting to bind PublicDemo to the same repo OR its linked worktree MUST FAIL.
        for same in [&repo_a, &wt_a] {
            let err = b
                .upsert_repo(
                    &proj.id,
                    RepoBinding {
                        id: String::new(),
                        label: "公開展示".into(),
                        role: RepoRole::PublicDemo,
                        remote_slug: Some("ellrin/demo-public".into()),
                        account: Some("ellrin".into()),
                        auto_rollup: true,
                    },
                    Some(same),
                )
                .unwrap_err();
            assert!(err.to_string().contains("git_common_dir"), "expected common dir rejection: {err}");
        }

        // Binding PublicDemo to a distinct repo succeeds.
        let pub_rb = b
            .upsert_repo(
                &proj.id,
                RepoBinding {
                    id: String::new(),
                    label: "公開展示".into(),
                    role: RepoRole::PublicDemo,
                    remote_slug: Some("ellrin/demo-public".into()),
                    account: Some("ellrin".into()),
                    auto_rollup: true,
                },
                Some(&repo_b),
            )
            .unwrap();
        assert!(!pub_rb.can_write());

        // Verify bindings.json has ZERO machine-local paths!
        let logical_raw = std::fs::read_to_string(data.join("projects").join(&proj.id).join("bindings.json")).unwrap();
        assert!(!logical_raw.contains(t.path().to_str().unwrap()), "local path leaked into bindings.json: {logical_raw}");
        assert!(!logical_raw.contains("repo-private"), "local path leaked: {logical_raw}");

        // Verify local-bindings.json stores the machine-local paths.
        let local_state = b.read_local().unwrap();
        assert!(local_state.repos.contains_key(&priv_rb.id));
        assert!(local_state.repos.contains_key(&pub_rb.id));

        // App bindings work on ANY project (not just kind:research), with optional subtitle.
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        b.upsert_app(
            &proj.id,
            AppBinding {
                app: "sc".into(),
                key: "deck-2026-12".into(),
                title: "期中報告".into(),
                subtitle: Some("deck-2026-12".into()),
                url: "lore-sc://open?deck=deck-2026-12".into(),
                added: today,
            },
        )
        .unwrap();
        let linked = b.projects_for_app("sc", "deck-2026-12").unwrap();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].id, proj.id);

        let view = b.view(&proj.id).unwrap();
        assert_eq!(view.repos.len(), 2);
        assert!(view.repos[0].can_write);
        assert!(!view.repos[1].can_write);
        assert_eq!(view.apps[0].subtitle.as_deref(), Some("deck-2026-12"));
    }

    #[test]
    fn scanner_filters_noise_merges_and_apply_rollup_is_idempotent() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("private/LoreChron");
        let local_file = t.path().join("app-support/LoreChron/local-bindings.json");
        let b = Bindings::at(&data, &local_file).unwrap();
        let proj = make_project(b.store(), "L-Chron 開發");

        let repo = t.path().join("work-repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"], None);

        // Commit 1 (baseline)
        std::fs::create_dir_all(repo.join("server")).unwrap();
        std::fs::write(repo.join("server/a.rs"), "fn a() {}\n").unwrap();
        git(&repo, &["add", "-A"], None);
        git(&repo, &["commit", "-q", "-m", "feat(server): 初始化排程 API"], Some("2026-12-27T10:00:00+08:00"));
        let sha1 = String::from_utf8_lossy(
            &clean_git_cmd(&repo).args(["rev-parse", "HEAD"]).output().unwrap().stdout,
        )
        .trim()
        .to_string();

        // Commit 2 (noise: Sync: update N files)
        std::fs::write(repo.join("server/a.rs"), "fn a() { /* sync */ }\n").unwrap();
        git(&repo, &["add", "-A"], None);
        git(&repo, &["commit", "-q", "-m", "Sync: update 3 files"], Some("2026-12-28T09:00:00+08:00"));

        // Branch & merge commit (should be excluded by --no-merges)
        git(&repo, &["checkout", "-q", "-b", "feat-ui"], None);
        std::fs::create_dir_all(repo.join("web")).unwrap();
        std::fs::write(repo.join("web/heatmap.js"), "// heatmap\n").unwrap();
        git(&repo, &["add", "-A"], None);
        git(&repo, &["commit", "-q", "-m", "feat(heatmap): 改為週一對齊 7 列矩陣"], Some("2026-12-28T14:00:00+08:00"));
        git(&repo, &["checkout", "-q", "main"], None);
        git(&repo, &["merge", "--no-ff", "-q", "-m", "Merge branch 'feat-ui'", "feat-ui"], Some("2026-12-28T15:00:00+08:00"));

        // Commit 4 (signal on same day)
        std::fs::write(repo.join("web/heatmap.css"), ".hm{}\n").unwrap();
        git(&repo, &["add", "-A"], None);
        git(&repo, &["commit", "-q", "-m", "fix(heatmap): 補上深淺色對比與月份表頭"], Some("2026-12-28T16:30:00+08:00"));
        let head = String::from_utf8_lossy(
            &clean_git_cmd(&repo).args(["rev-parse", "HEAD"]).output().unwrap().stdout,
        )
        .trim()
        .to_string();

        let rb = b
            .upsert_repo(
                &proj.id,
                RepoBinding {
                    id: String::new(),
                    label: "LoreForge".into(),
                    role: RepoRole::PublicDemo, // read-only: scan + rollup must still work without touching repo
                    remote_slug: Some("ellrin/LoreForge".into()),
                    account: Some("ellrin".into()),
                    auto_rollup: true,
                },
                Some(&repo),
            )
            .unwrap();

        // Scan <sha1>..HEAD
        let scan = scan_new_commits(&rb.id, &rb.label, &repo, Some(&sha1), 50).unwrap();
        assert_eq!(scan.from_sha.as_deref(), Some(sha1.as_str()));
        assert_eq!(scan.head_sha.as_deref(), Some(head.as_str()));
        assert_eq!(scan.filtered_out, 1, "Sync: update 3 files filtered");
        assert_eq!(scan.commits.len(), 2, "merge commit excluded, 2 real commits kept");
        assert_eq!(scan.groups.len(), 1);
        assert_eq!(scan.groups[0].theme, "heatmap");

        // Prompt & parser round-trip
        let prompt = rollup_prompt(&RollupAsk {
            project_name: proj.name.clone(),
            repo_id: rb.id.clone(),
            repo_label: rb.label.clone(),
            scan: scan.clone(),
            known_tags: vec!["ui".into(), "chron".into()],
        });
        assert!(prompt.user.contains("週一對齊 7 列矩陣"));
        assert!(prompt.schema.is_some());

        let parsed = rollup_parse(
            "```json\n{\"items\":[{\"date\":\"2026-12-28\",\"text\":\"完成 12 週熱度圖週一對齊改版與深淺色月份表頭\",\"tags\":[\"ui\"]}]}\n```",
            &scan,
        )
        .unwrap();
        assert_eq!(parsed.len(), 1);

        // Fallback deterministic rollup also produces concise Traditional Chinese output.
        let det = deterministic_rollup(&scan);
        assert_eq!(det.len(), 1);
        assert!(det[0].text.contains("【LoreForge·heatmap】"));

        // Apply rollup via Store::lock: creates entry with Origin::App and git:<repo_id>:<from>..<to> ref.
        let applied = b.apply_rollup(&proj.id, &scan, &parsed, "2026-12-29T12:00:00+08:00").unwrap();
        assert_eq!(applied.created.len(), 1);
        assert_eq!(applied.created[0].origin, Origin::App);
        let expected_ref = format!("git:{}:{}..{}", rb.id, &sha1[..7], &head[..7]);
        assert_eq!(applied.created[0].refs, vec![expected_ref.clone()]);
        assert_eq!(applied.advanced_to.as_deref(), Some(head.as_str()));

        // Local cursor advanced.
        let loc = b.read_local().unwrap();
        assert_eq!(loc.repos[&rb.id].last_seen_sha.as_deref(), Some(head.as_str()));
        assert_eq!(loc.repos[&rb.id].last_synced_at.as_deref(), Some("2026-12-29T12:00:00+08:00"));

        // Idempotent: re-applying the exact same scan + items creates 0 duplicates.
        let again = b.apply_rollup(&proj.id, &scan, &parsed, "2026-12-29T12:05:00+08:00").unwrap();
        assert_eq!(again.created.len(), 0);
        assert_eq!(again.skipped_existing, 1);

        let d = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        assert_eq!(b.store().entries(&proj.id, d, d).unwrap().len(), 1);

        // Next scan from updated last_seen_sha sees 0 new commits.
        let next_scan = scan_new_commits(&rb.id, &rb.label, &repo, Some(&head), 50).unwrap();
        assert!(next_scan.commits.is_empty());
    }

    #[test]
    fn report_app_progress_works_for_any_project_and_is_idempotent() {
        let t = tempfile::tempdir().unwrap();
        let b = Bindings::at(&t.path().join("data"), t.path().join("local.json")).unwrap();
        let proj = make_project(b.store(), "一般教學專案");
        let day = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();

        let e1 = b
            .report_app_progress(
                &proj.id,
                "pc",
                "【L-Paper】完成方法章節初稿",
                vec!["lore-pc://open?path=method.tex".into()],
                vec!["paper".into()],
                day,
            )
            .unwrap();
        let e2 = b
            .report_app_progress(
                &proj.id,
                "pc",
                "【L-Paper】完成方法章節初稿",
                vec!["lore-pc://open?path=method.tex".into()],
                vec!["paper".into()],
                day,
            )
            .unwrap();
        assert_eq!(e1.id, e2.id);
        assert_eq!(e1.origin, Origin::App);
        assert_eq!(b.store().entries(&proj.id, day, day).unwrap().len(), 1);
    }

    #[test]
    fn scanner_refuses_subfolder_inside_parent_repo() {
        let t = tempfile::tempdir().unwrap();
        let parent = t.path().join("LoreForge");
        let sub = parent.join("private/uninit");
        std::fs::create_dir_all(&sub).unwrap();
        git(&parent, &["init", "-q", "-b", "main"], None);
        assert!(scan_new_commits("rb_01TEST", "Uninit", &sub, None, 20).is_err());
    }

    #[test]
    fn noise_filter_and_rollup_parser_edge_cases() {
        assert!(is_noise_commit("Sync: update 5 files"));
        assert!(is_noise_commit("Sync: update 1 file"));
        assert!(is_noise_commit("Merge branch 'main' into feat"));
        assert!(is_noise_commit("Merge pull request #42 from ellrin/fix"));
        assert!(is_noise_commit("WIP"));
        assert!(!is_noise_commit("feat(sync): 支援自動整理進度"));
        assert!(!is_noise_commit("修復熱度圖月份對齊"));

        let scan = CommitScan {
            repo_id: "rb_01TEST".into(),
            repo_label: "Demo".into(),
            from_sha: Some("1111111aaaa".into()),
            head_sha: Some("2222222bbbb".into()),
            commits: vec![ScannedCommit {
                sha: "2222222bbbb".into(),
                short_sha: "2222222".into(),
                date: NaiveDate::from_ymd_opt(2026, 12, 29).unwrap(),
                subject: "feat: ok".into(),
                files: vec!["src/lib.rs".into()],
            }],
            groups: vec![],
            filtered_out: 0,
        };
        // Bare JSON array works.
        let bare = rollup_parse("[{\"date\":\"2026-12-29\",\"text\":\"完成核心模組\"}]", &scan).unwrap();
        assert_eq!(bare.len(), 1);
        assert_eq!(bare[0].range.as_deref(), Some("1111111..2222222"));

        // Malformed / missing fields return Err (triggering deterministic fallback).
        assert!(rollup_parse("{\"items\":[{\"text\":\"缺日期\"}]}", &scan).is_err());
        assert!(rollup_parse("{\"items\":[{\"date\":\"not-a-date\",\"text\":\"壞日期\"}]}", &scan).is_err());
        assert!(rollup_parse("{\"items\":[]}", &scan).is_err());
        assert!(rollup_parse("not json at all", &scan).is_err());
    }

    #[test]
    fn replace_bindings_preserves_cursor_cleans_removed_and_enforces_isolation() {
        let t = tempfile::tempdir().unwrap();
        let b = Bindings::at(&t.path().join("data"), t.path().join("local.json")).unwrap();
        let proj = make_project(b.store(), "整合專案");

        let r1 = t.path().join("r1");
        let r2 = t.path().join("r2");
        std::fs::create_dir_all(&r1).unwrap();
        std::fs::create_dir_all(&r2).unwrap();
        git(&r1, &["init", "-q", "-b", "main"], None);
        std::fs::write(r1.join("a.txt"), "1\n").unwrap();
        git(&r1, &["add", "-A"], None);
        git(&r1, &["commit", "-q", "-m", "Sync: update 1 file"], Some("2026-12-29T10:00:00+08:00"));
        git(&r2, &["init", "-q", "-b", "main"], None);

        let rb1 = b
            .upsert_repo(
                &proj.id,
                RepoBinding {
                    id: String::new(),
                    label: "R1".into(),
                    role: RepoRole::PrivateWork,
                    remote_slug: Some("ellrin/r1".into()),
                    account: Some("ellrin".into()),
                    auto_rollup: true,
                },
                Some(&r1),
            )
            .unwrap();

        // Noise-only scan still advances last_seen_sha on apply_rollup with empty items.
        let scan = scan_new_commits(&rb1.id, "R1", &r1, None, 20).unwrap();
        assert!(scan.commits.is_empty());
        assert_eq!(scan.filtered_out, 1);
        let applied = b.apply_rollup(&proj.id, &scan, &[], "2026-12-29T11:00:00+08:00").unwrap();
        assert!(applied.created.is_empty());
        assert!(applied.advanced_to.is_some());
        let saved_sha = applied.advanced_to.clone();

        // replace_bindings keeping rb1 and adding rb2 preserves rb1's cursor.
        let view = b
            .replace_bindings(
                &proj.id,
                vec![
                    (rb1.clone(), None),
                    (
                        RepoBinding {
                            id: String::new(),
                            label: "R2".into(),
                            role: RepoRole::PublicDemo,
                            remote_slug: Some("ellrin/r2".into()),
                            account: None,
                            auto_rollup: true,
                        },
                        Some(r2.clone()),
                    ),
                ],
                vec![],
            )
            .unwrap();
        assert_eq!(view.repos.len(), 2);
        assert_eq!(view.repos[0].local.as_ref().and_then(|l| l.last_seen_sha.clone()), saved_sha);

        // replace_bindings with PrivateWork & PublicDemo pointing to same repo MUST FAIL.
        let bad = b.replace_bindings(
            &proj.id,
            vec![
                (rb1.clone(), Some(r1.clone())),
                (
                    RepoBinding {
                        id: String::new(),
                        label: "BadPublic".into(),
                        role: RepoRole::PublicDemo,
                        remote_slug: Some("ellrin/bad".into()),
                        account: None,
                        auto_rollup: true,
                    },
                    Some(r1.clone()),
                ),
            ],
            vec![],
        );
        assert!(bad.is_err());

        // Dropping rb2 via replace_bindings removes its local state cleanly.
        let dropped_id = view.repos[1].binding.id.clone();
        b.replace_bindings(&proj.id, vec![(rb1.clone(), None)], vec![]).unwrap();
        assert!(!b.read_local().unwrap().repos.contains_key(&dropped_id));
    }
}
