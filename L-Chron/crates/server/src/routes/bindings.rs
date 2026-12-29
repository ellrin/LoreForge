//! Multi-repo & cross-app bindings, in-app private repo creation, and automatic Git commit rollup.
//!
//! Routes (wired in `lib.rs::router`, keeping `api_routes()` aligned with `docs/l-chron-api.md`):
//! - `GET  /api/bindings/accounts`                        → `{ accounts: string[] }`
//! - `GET  /api/projects/{pid}/bindings`                  → `ProjectBindingsView`
//! - `PUT  /api/projects/{pid}/bindings`                  → `ProjectBindingsView`
//! - `POST /api/projects/{pid}/bindings/create-private-repo` → `{ created, binding, view }`
//! - `POST /api/sync/git`                                 → `SyncReport` (all projects)
//! - `POST /api/projects/{pid}/sync/git`                  → `SyncReport` (one project)
//!
//! Hard invariants:
//! - `PublicDemo` repos are strictly read-only (`can_write == false`), never written/committed/pushed.
//! - `PrivateWork` repos with a remote must pass `lore_gitsync::Gh::ensure_private_writable`
//!   (hard-rejecting `PUBLIC` remotes and non-own-repo parent fall-through).
//! - Logical bindings (`private/LoreChron/projects/<pid>/bindings.json`) never store machine-local
//!   paths; local paths and scan cursors live in `Application Support/LoreChron/local-bindings.json`.
//! - Git rollup writes concise `Entry` items directly (`Origin::App`, `git:<repo_id>:<from>..<to>`)
//!   with LLM summarization (`ch-git-rollup`) and deterministic offline fallback.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use lore_chron::bindings::{
    AppBinding, Bindings, GIT_ROLLUP_TASK, ProjectBindingsView, RepoBinding, RepoRole, RollupAsk,
    deterministic_rollup, rollup_parse, rollup_prompt, scan_new_commits,
};
use lore_gitsync::{ErrorKind as GitErrorKind, GitError, github_slug, is_own_repo, valid_github_name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::api::{ApiError, P, Res};

fn default_true() -> bool {
    true
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/bindings/accounts", get(accounts))
        .route("/api/bindings/inspect", post(inspect_repo))
        .route("/api/projects/{pid}/bindings", get(get_bindings).put(put_bindings))
        .route("/api/projects/{pid}/bindings/create-private-repo", post(create_private_repo))
        .route("/api/sync/git", post(sync_all))
        .route("/api/projects/{pid}/sync/git", post(sync_one))
}

fn map_git_error(e: GitError) -> ApiError {
    let status = match e.kind {
        GitErrorKind::PublicRepo | GitErrorKind::LocalOnly | GitErrorKind::NotRepo => StatusCode::BAD_REQUEST,
        GitErrorKind::Exists => StatusCode::CONFLICT,
        GitErrorKind::Auth => StatusCode::UNAUTHORIZED,
        GitErrorKind::Offline => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::BAD_REQUEST,
    };
    ApiError { status, body: json!({ "error": e.message }) }
}

/// Read `remote.origin.url` from a verified own repo without ever inheriting a parent repo.
fn read_origin_url(dir: &Path) -> Option<String> {
    if !is_own_repo(dir) {
        return None;
    }
    let mut cmd = std::process::Command::new("git");
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        cmd.env_remove(k);
    }
    let out = cmd
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .arg("-C")
        .arg(dir)
        .args(["config", "--local", "--get", "remote.origin.url"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub async fn accounts(State(s): State<Shared>) -> Res<Json<Value>> {
    if s.isolated && !s.gh.bin.exists() {
        return Ok(Json(json!({ "accounts": [] })));
    }
    let list = s.gh.accounts().await;
    Ok(Json(json!({ "accounts": list })))
}

#[derive(Deserialize)]
pub struct InspectRepoBody {
    pub path: PathBuf,
}

fn read_all_remote_urls(dir: &Path) -> Vec<String> {
    if !is_own_repo(dir) {
        return vec![];
    }
    let mut cmd = std::process::Command::new("git");
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        cmd.env_remove(k);
    }
    let out = cmd
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .arg("-C")
        .arg(dir)
        .args(["remote", "-v"])
        .output();
    let Ok(out) = out else { return vec![] };
    if !out.status.success() {
        return vec![];
    }
    let mut urls = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(url) = line.split_whitespace().nth(1) {
            if !urls.iter().any(|u| u == url) {
                urls.push(url.to_string());
            }
        }
    }
    urls
}

pub async fn inspect_repo(State(s): State<Shared>, Json(body): Json<InspectRepoBody>) -> Res<Json<Value>> {
    let dir = body.path;
    if !dir.is_dir() || !is_own_repo(&dir) {
        return Ok(Json(json!({
            "is_own_repo": false,
            "visibility": "none",
            "remote_slug": null,
            "suggested_role": "private_work",
            "hint": "不是獨立 Git 倉庫"
        })));
    }
    let origin = read_origin_url(&dir);
    let urls = read_all_remote_urls(&dir);
    let slug = origin.as_deref().and_then(github_slug).or_else(|| urls.iter().find_map(|u| github_slug(u)));
    if urls.is_empty() {
        return Ok(Json(json!({
            "is_own_repo": true,
            "visibility": "local_only",
            "remote_slug": null,
            "suggested_role": "private_work",
            "hint": "純本機 Git 倉庫"
        })));
    }
    let mut vis = lore_gitsync::Visibility::Private;
    for url in &urls {
        let v = s.gh.remote_visibility(url, None).await;
        match v {
            lore_gitsync::Visibility::Public => { vis = lore_gitsync::Visibility::Public; break; }
            lore_gitsync::Visibility::Offline => { vis = lore_gitsync::Visibility::Offline; }
            lore_gitsync::Visibility::Private | lore_gitsync::Visibility::LocalOnly => {}
        }
    }
    let (vis_str, suggested, hint) = match vis {
        lore_gitsync::Visibility::Public => ("public", "public_demo", "偵測為公開 repo（唯讀）"),
        lore_gitsync::Visibility::Private => ("private", "private_work", "偵測為私人 repo"),
        lore_gitsync::Visibility::Offline => ("offline", "private_work", "離線無法確認遠端可見度"),
        lore_gitsync::Visibility::LocalOnly => ("local_only", "private_work", "純本機 Git 倉庫"),
    };
    Ok(Json(json!({
        "is_own_repo": true,
        "visibility": vis_str,
        "remote_slug": slug,
        "suggested_role": suggested,
        "hint": hint
    })))
}

pub async fn get_bindings(State(s): State<Shared>, p: P) -> Res<Json<ProjectBindingsView>> {
    let pid = p.pid().to_string();
    let b = s.bindings()?;
    let view = tokio::task::spawn_blocking(move || b.view(&pid))
        .await
        .map_err(|e| ApiError::internal(format!("讀取綁定失敗：{e}")))??;
    Ok(Json(view))
}

#[derive(Deserialize)]
pub struct RepoBindingInput {
    #[serde(default)]
    pub id: String,
    pub label: String,
    pub role: RepoRole,
    #[serde(default)]
    pub remote_slug: Option<String>,
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default = "default_true")]
    pub auto_rollup: bool,
    /// Machine-local checkout path (stored only in `local-bindings.json`, never in `bindings.json`).
    #[serde(default)]
    pub path: Option<PathBuf>,
}

#[derive(Deserialize)]
pub struct PutBindingsBody {
    #[serde(default)]
    pub repos: Vec<RepoBindingInput>,
    #[serde(default)]
    pub apps: Vec<AppBinding>,
}

pub async fn put_bindings(State(s): State<Shared>, p: P, Json(body): Json<PutBindingsBody>) -> Res<Json<ProjectBindingsView>> {
    let pid = p.pid().to_string();
    let prev = {
        let b = s.bindings()?;
        let pid_c = pid.clone();
        tokio::task::spawn_blocking(move || b.view(&pid_c))
            .await
            .map_err(|e| ApiError::internal(format!("讀取綁定失敗：{e}")))??
    };
    let prev_map: BTreeMap<String, (RepoRole, Option<PathBuf>)> = prev
        .repos
        .into_iter()
        .map(|rv| (rv.binding.id, (rv.binding.role, rv.local.map(|l| l.path))))
        .collect();

    let mut pairs: Vec<(RepoBinding, Option<PathBuf>)> = Vec::with_capacity(body.repos.len());

    for item in body.repos {
        let loc = item
            .path
            .filter(|p| !p.as_os_str().is_empty());

        let mut remote_slug = item
            .remote_slug
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty());

        if let Some(dir) = loc.as_deref() {
            if !is_own_repo(dir) {
                return Err(ApiError::bad(format!(
                    "「{}」的本機資料夾不是獨立的 Git repository（不允許退回上層資料夾）",
                    item.label.trim()
                )));
            }
            let needs_private_check = item.role == RepoRole::PrivateWork
                && match prev_map.get(&item.id) {
                    Some((prev_role, prev_path)) => {
                        *prev_role != RepoRole::PrivateWork
                            || prev_path.as_deref().map(|pp| std::fs::canonicalize(pp).unwrap_or_else(|_| pp.to_path_buf()))
                                != Some(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()))
                    }
                    None => true,
                };
            if needs_private_check {
                let access = s
                    .gh
                    .ensure_private_writable(dir, item.account.as_deref())
                    .await
                    .map_err(|e| {
                        if e.kind == GitErrorKind::PublicRepo {
                            ApiError::bad("私人工作 repo 不可綁定公開 repository；若只需唯讀整理，請改選「公開展示（唯讀）」")
                        } else {
                            map_git_error(e)
                        }
                    })?;
                if remote_slug.is_none() {
                    remote_slug = access.slug;
                }
            } else if remote_slug.is_none() {
                if let Some(origin) = read_origin_url(dir) {
                    remote_slug = github_slug(&origin);
                }
            }
        }

        let binding = RepoBinding {
            id: item.id,
            label: item.label,
            role: item.role,
            remote_slug,
            account: item.account,
            auto_rollup: item.auto_rollup,
        };
        pairs.push((binding, loc));
    }

    let b = s.bindings()?;
    let apps = body.apps;
    let view = tokio::task::spawn_blocking(move || b.replace_bindings(&pid, pairs, apps))
        .await
        .map_err(|e| ApiError::internal(format!("儲存綁定失敗：{e}")))??;
    Ok(Json(view))
}

#[derive(Deserialize)]
pub struct CreatePrivateRepoBody {
    pub path: PathBuf,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub account: Option<String>,
    pub name: String,
    #[serde(default = "default_true")]
    pub auto_rollup: bool,
}

pub async fn create_private_repo(State(s): State<Shared>, p: P, Json(body): Json<CreatePrivateRepoBody>) -> Res<Json<Value>> {
    let pid = p.pid().to_string();
    // Ensure project exists before touching filesystem or GitHub.
    s.store()?.project(&pid)?;

    if body.path.as_os_str().is_empty() {
        return Err(ApiError::bad("請選擇本機資料夾"));
    }
    let raw_name = body.name.trim();
    if raw_name.is_empty() {
        return Err(ApiError::bad("請輸入 repository 名稱"));
    }

    let account = match body.account.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => a.to_string(),
        None => {
            let list = s.gh.accounts().await;
            list.into_iter().next().ok_or_else(|| {
                ApiError::bad("尚未登入 GitHub CLI（gh），請先登入後再建立私人 repo")
            })?
        }
    };
    if !valid_github_name(&account) {
        return Err(ApiError::bad(format!("GitHub 帳號格式不對：{account}")));
    }

    let owner_repo = if raw_name.contains('/') {
        raw_name.to_string()
    } else {
        format!("{account}/{raw_name}")
    };

    let created = s
        .gh
        .create_private_repo(&account, &owner_repo, &body.path)
        .await
        .map_err(map_git_error)?;

    let label = if body.label.trim().is_empty() {
        created
            .slug
            .split('/')
            .nth(1)
            .unwrap_or(&created.slug)
            .to_string()
    } else {
        body.label.trim().to_string()
    };

    let repo_binding = RepoBinding {
        id: String::new(),
        label,
        role: RepoRole::PrivateWork,
        remote_slug: Some(created.slug.clone()),
        account: Some(created.account.clone()),
        auto_rollup: body.auto_rollup,
    };

    let b = s.bindings()?;
    let path = body.path.clone();
    let (binding, view) = tokio::task::spawn_blocking(move || -> lore_chron::Result<_> {
        let saved = b.upsert_repo(&pid, repo_binding, Some(&path))?;
        let view = b.view(&pid)?;
        Ok((saved, view))
    })
    .await
    .map_err(|e| ApiError::internal(format!("寫入綁定失敗：{e}")))??;

    Ok(Json(json!({
        "created": created,
        "binding": binding,
        "view": view,
    })))
}

#[derive(Deserialize, Default)]
pub struct SyncBody {
    /// True for manual 1-click「整理」; false for background startup auto-rollup (skips `auto_rollup: false`).
    #[serde(default)]
    pub force: bool,
}

#[derive(Serialize)]
pub struct RepoSyncResult {
    pub project_id: String,
    pub project_name: String,
    pub repo_id: String,
    pub repo_label: String,
    pub commits: usize,
    pub filtered_out: usize,
    pub created: usize,
    pub skipped_existing: usize,
    pub used_llm: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct SyncReport {
    pub created: usize,
    pub projects_updated: usize,
    pub repos_scanned: usize,
    pub results: Vec<RepoSyncResult>,
}

fn known_tags_for(store: &lore_chron::store::Store, project: &lore_chron::types::Project) -> Vec<String> {
    let mut tags = Vec::new();
    let mut seen = HashSet::new();
    for t in &project.tags {
        if !t.starts_with("kind:") && seen.insert(t.clone()) {
            tags.push(t.clone());
        }
    }
    if let Ok(ms) = store.milestones(&project.id) {
        for m in ms {
            for t in m.tags {
                if seen.insert(t.clone()) {
                    tags.push(t);
                    if tags.len() >= 12 {
                        return tags;
                    }
                }
            }
        }
    }
    tags.truncate(12);
    tags
}

async fn sync_project_inner(s: &Shared, b: &Bindings, project: &lore_chron::types::Project, view: &ProjectBindingsView, force: bool) -> Vec<RepoSyncResult> {
    let mut results = Vec::new();
    let known_tags = s.store().map(|st| known_tags_for(&st, project)).unwrap_or_default();
    let taiwan = lore_llm::zhtw::from_home(s.home.as_ref());
    let synced_at = chrono::Local::now().to_rfc3339();

    for rv in &view.repos {
        if !force && !rv.binding.auto_rollup {
            continue;
        }
        let Some(local) = &rv.local else {
            continue;
        };
        if !local.path.is_dir() {
            results.push(RepoSyncResult {
                project_id: project.id.clone(),
                project_name: project.name.clone(),
                repo_id: rv.binding.id.clone(),
                repo_label: rv.binding.label.clone(),
                commits: 0,
                filtered_out: 0,
                created: 0,
                skipped_existing: 0,
                used_llm: false,
                error: Some(format!("找不到本機資料夾：{}", local.path.display())),
            });
            continue;
        }

        let repo_id = rv.binding.id.clone();
        let repo_label = rv.binding.label.clone();
        let repo_path = local.path.clone();
        let last_sha = local.last_seen_sha.clone();

        let scan = match tokio::task::spawn_blocking(move || {
            scan_new_commits(&repo_id, &repo_label, &repo_path, last_sha.as_deref(), 0)
        })
        .await
        {
            Ok(Ok(sc)) => sc,
            Ok(Err(e)) => {
                results.push(RepoSyncResult {
                    project_id: project.id.clone(),
                    project_name: project.name.clone(),
                    repo_id: rv.binding.id.clone(),
                    repo_label: rv.binding.label.clone(),
                    commits: 0,
                    filtered_out: 0,
                    created: 0,
                    skipped_existing: 0,
                    used_llm: false,
                    error: Some(e.to_string()),
                });
                continue;
            }
            Err(e) => {
                results.push(RepoSyncResult {
                    project_id: project.id.clone(),
                    project_name: project.name.clone(),
                    repo_id: rv.binding.id.clone(),
                    repo_label: rv.binding.label.clone(),
                    commits: 0,
                    filtered_out: 0,
                    created: 0,
                    skipped_existing: 0,
                    used_llm: false,
                    error: Some(format!("掃描中斷：{e}")),
                });
                continue;
            }
        };

        let commit_count = scan.commits.len();
        let filtered_out = scan.filtered_out;

        if scan.commits.is_empty() {
            // Even when all new commits were filtered noise, advance cursor to head_sha.
            if scan.head_sha != local.last_seen_sha && scan.head_sha.is_some() {
                let _ = b.apply_rollup(&project.id, &scan, &[], &synced_at);
            }
            results.push(RepoSyncResult {
                project_id: project.id.clone(),
                project_name: project.name.clone(),
                repo_id: rv.binding.id.clone(),
                repo_label: rv.binding.label.clone(),
                commits: 0,
                filtered_out,
                created: 0,
                skipped_existing: 0,
                used_llm: false,
                error: None,
            });
            continue;
        }

        let ask = RollupAsk {
            project_name: project.name.clone(),
            repo_id: rv.binding.id.clone(),
            repo_label: rv.binding.label.clone(),
            scan: scan.clone(),
            known_tags: known_tags.clone(),
        };
        let prompt = rollup_prompt(&ask);
        let (items, used_llm) = match s.models.complete(GIT_ROLLUP_TASK, &prompt).await {
            Ok(answer) => match rollup_parse(&answer, &scan) {
                Ok(mut parsed) => {
                    if taiwan {
                        for it in &mut parsed {
                            it.text = lore_llm::zhtw::to_taiwan(&it.text);
                        }
                    }
                    (parsed, true)
                }
                Err(_) => (deterministic_rollup(&scan), false),
            },
            Err(_) => (deterministic_rollup(&scan), false),
        };

        match b.apply_rollup(&project.id, &scan, &items, &synced_at) {
            Ok(applied) => {
                results.push(RepoSyncResult {
                    project_id: project.id.clone(),
                    project_name: project.name.clone(),
                    repo_id: rv.binding.id.clone(),
                    repo_label: rv.binding.label.clone(),
                    commits: commit_count,
                    filtered_out,
                    created: applied.created.len(),
                    skipped_existing: applied.skipped_existing,
                    used_llm,
                    error: None,
                });
            }
            Err(e) => {
                results.push(RepoSyncResult {
                    project_id: project.id.clone(),
                    project_name: project.name.clone(),
                    repo_id: rv.binding.id.clone(),
                    repo_label: rv.binding.label.clone(),
                    commits: commit_count,
                    filtered_out,
                    created: 0,
                    skipped_existing: 0,
                    used_llm,
                    error: Some(e.to_string()),
                });
            }
        }
    }
    results
}

fn finish_report(s: &Shared, results: Vec<RepoSyncResult>) -> SyncReport {
    let created: usize = results.iter().map(|r| r.created).sum();
    let projects_updated = results
        .iter()
        .filter(|r| r.created > 0)
        .map(|r| r.project_id.as_str())
        .collect::<HashSet<_>>()
        .len();
    let repos_scanned = results.len();
    if created > 0 {
        s.sync_index();
    }
    SyncReport { created, projects_updated, repos_scanned, results }
}

pub async fn sync_all(State(s): State<Shared>, body: Option<Json<SyncBody>>) -> Res<Json<SyncReport>> {
    let force = body.map(|b| b.0.force).unwrap_or(false);
    let _guard = s.sync_lock.lock().await;
    let b = s.bindings()?;
    let projects = b.list_projects_with_bindings()?;
    let mut results = Vec::new();
    for (project, view) in projects {
        if view.repos.is_empty() {
            continue;
        }
        results.extend(sync_project_inner(&s, &b, &project, &view, force).await);
    }
    Ok(Json(finish_report(&s, results)))
}

pub async fn sync_one(State(s): State<Shared>, p: P, body: Option<Json<SyncBody>>) -> Res<Json<SyncReport>> {
    let pid = p.pid().to_string();
    let force = body.map(|b| b.0.force).unwrap_or(true);
    let _guard = s.sync_lock.lock().await;
    let b = s.bindings()?;
    let project = s.store()?.project(&pid)?;
    let view = b.view(&pid)?;
    let results = sync_project_inner(&s, &b, &project, &view, force).await;
    Ok(Json(finish_report(&s, results)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_rollup_task_is_in_tasks_toml() {
        let tasks: toml::Value = toml::from_str(crate::TASKS).unwrap();
        let entry = tasks["task"].get(GIT_ROLLUP_TASK).expect("ch-git-rollup in tasks.toml");
        assert_eq!(entry["needs"]["json"].as_bool(), Some(true));
        assert_eq!(entry["offline"].as_bool(), Some(true));
    }
}
