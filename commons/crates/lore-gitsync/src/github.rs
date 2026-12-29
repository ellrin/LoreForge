//! Reusable GitHub visibility checks, multi-account `gh` private repo creation,
//! own-repo / worktree isolation helpers, and hard private-only write guards.
//!
//! References `L-Control/crates/ct-server/src/backup.rs` and `scripts/lib/private.sh`.
//! Tokens are never written to `.git/config` and the global `gh` active account is
//! never switched.

use crate::{ErrorKind, GitError, Repo, local_only_marker, vcs};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

const HOST: &str = "github.com";

/// Per-repo local git config key recording which GitHub account owns this repo's remote.
pub const ACCOUNT_CONFIG_KEY: &str = "lore.github-account";
const LEGACY_BACKUP_ACCOUNT_KEY: &str = "lore.backup-account";

/// Visibility classification of a git remote (or pure local repository).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Private,
    Public,
    Offline,
    LocalOnly,
}

/// Result of [`ensure_private_writable`] / [`Gh::ensure_private_writable`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritableAccess {
    pub visibility: Visibility,
    /// True only when all configured remotes are verified `PRIVATE`.
    /// False for pure local `.git` repos (no remote).
    pub can_push: bool,
    /// True for both verified private repos and pure local `.git` repos.
    pub can_record_locally: bool,
    /// Sanitized `origin` URL, if any.
    pub remote: Option<String>,
    /// `owner/repo` slug when `origin` is on GitHub.
    pub slug: Option<String>,
}

/// Result of [`Gh::create_private_repo`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedPrivateRepo {
    pub slug: String,
    pub remote_url: String,
    pub account: String,
    pub visibility: Visibility,
}

fn clear_git_env_std(cmd: &mut std::process::Command) {
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        cmd.env_remove(k);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C").stdin(Stdio::null());
}

fn clear_git_env_tokio(cmd: &mut tokio::process::Command) {
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        cmd.env_remove(k);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C").stdin(Stdio::null());
}

fn canonical_or_self(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// True only when `dir` is itself the top-level worktree of its own git repository
/// (including linked worktrees where `.git` is a file). Never accidentally matches
/// an enclosing parent repository such as LoreForge.
pub fn is_own_repo(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let mut cmd = std::process::Command::new("git");
    clear_git_env_std(&mut cmd);
    let Ok(out) = cmd.arg("-C").arg(dir).args(["rev-parse", "--show-toplevel"]).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let top = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if top.is_empty() {
        return false;
    }
    canonical_or_self(Path::new(&top)) == canonical_or_self(dir)
}

/// Canonical path of `dir`'s git common directory (`git rev-parse --git-common-dir`),
/// returning `None` if `dir` is not its own repository ([`is_own_repo`]).
///
/// Two linked worktrees of the same repository return the exact same path, allowing
/// callers to detect and forbid sharing one repository across incompatible roles.
pub fn git_common_dir(dir: &Path) -> Option<PathBuf> {
    if !is_own_repo(dir) {
        return None;
    }
    let mut cmd = std::process::Command::new("git");
    clear_git_env_std(&mut cmd);
    let out = cmd.arg("-C").arg(dir).args(["rev-parse", "--git-common-dir"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(&raw);
    let resolved = if path.is_absolute() { path } else { dir.join(path) };
    Some(canonical_or_self(&resolved))
}

/// Valid GitHub account, organization, or repository name (safe in shell-evaluated git config).
pub fn valid_github_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with(['-', '.'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// Split a host+path remote URL into `(host_lower, path_after_host)`.
fn parse_host_and_path(url: &str) -> Option<(String, String)> {
    let u = url.trim();
    if u.is_empty() || u.chars().any(char::is_whitespace) {
        return None;
    }
    // Scheme form: https://[user@]host[:port]/path, ssh://git@host[:port]/path, git://...
    if let Some((scheme, rest)) = u.split_once("://") {
        let scheme_ok = matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "ssh" | "git" | "git+ssh");
        if !scheme_ok {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
        let host = host_port.split_once(':').map(|(h, _)| h).unwrap_or(host_port);
        if host.is_empty() || path.is_empty() {
            return None;
        }
        return Some((host.to_ascii_lowercase(), path.to_string()));
    }
    // SCP-like SSH form: [user@]host:path (must not start with / or contain / before :)
    if let Some((left, path)) = u.split_once(':') {
        if left.contains('/') || left.is_empty() || path.is_empty() {
            return None;
        }
        let host = left.rsplit_once('@').map(|(_, h)| h).unwrap_or(left);
        if host.is_empty() {
            return None;
        }
        return Some((host.to_ascii_lowercase(), path.to_string()));
    }
    None
}

/// Extract `owner/repo` from a GitHub remote URL (HTTPS or SSH).
/// Rejects lookalike hosts (`evil-github.com`, `github.com.evil.com`), local paths, and malformed slugs.
pub fn github_slug(url: &str) -> Option<String> {
    let (host, path) = parse_host_and_path(url)?;
    if !matches!(host.as_str(), "github.com" | "www.github.com" | "ssh.github.com") {
        return None;
    }
    let clean = path.trim_start_matches('/').trim_end_matches('/');
    let clean = clean.strip_suffix(".git").unwrap_or(clean);
    let mut parts = clean.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if !valid_github_name(owner) || !valid_github_name(repo) {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

/// Canonical `https://<forge>/<path>` form of a GitHub, GitLab, or Bitbucket URL (HTTPS or SSH).
/// Returns `None` for non-forge hosts or local paths.
pub fn forge_https_url(url: &str) -> Option<String> {
    let (host, path) = parse_host_and_path(url)?;
    let canonical_host = match host.as_str() {
        "github.com" | "www.github.com" | "ssh.github.com" => "github.com",
        "gitlab.com" | "www.gitlab.com" | "altssh.gitlab.com" => "gitlab.com",
        "bitbucket.org" | "www.bitbucket.org" | "altssh.bitbucket.org" => "bitbucket.org",
        _ => return None,
    };
    let clean = path.trim_start_matches('/');
    if clean.is_empty() || !clean.contains('/') {
        return None;
    }
    Some(format!("https://{canonical_host}/{clean}"))
}

/// Multi-account `gh` CLI wrapper. Never switches the global active `gh` account and
/// never writes tokens to disk or `.git/config`.
#[derive(Debug, Clone)]
pub struct Gh {
    pub bin: PathBuf,
    pub git_bin: PathBuf,
    /// Extra `-c key=value` passed to git (empty in production; tests point `github.com` at a local folder).
    pub git: Vec<(String, String)>,
    pub timeout: Duration,
}

impl Default for Gh {
    fn default() -> Gh {
        let bin = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from("gh"));
        Gh {
            bin,
            git_bin: PathBuf::from("git"),
            git: vec![],
            timeout: Duration::from_secs(20),
        }
    }
}

impl Gh {
    fn command(&self, args: &[&str], token: Option<&str>) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(&self.bin);
        c.args(args)
            .env("GH_PROMPT_DISABLED", "1")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        if let Some(t) = token {
            c.env("GH_TOKEN", t);
        }
        c
    }

    async fn run(&self, args: &[&str], token: Option<&str>) -> Result<String, GitError> {
        let out = tokio::time::timeout(self.timeout, self.command(args, token).output())
            .await
            .map_err(|_| GitError::new(ErrorKind::Offline, "GitHub 沒有回應（逾時）", "gh timed out"))?
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    GitError::new(ErrorKind::Other, "找不到 gh，請先安裝 GitHub CLI", e.to_string())
                } else {
                    GitError::new(ErrorKind::Other, format!("無法執行 gh：{e}"), e.to_string())
                }
            })?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let kind = vcs::classify(&stderr);
            let msg = if stderr.is_empty() {
                format!("gh {} 失敗", args.first().copied().unwrap_or(""))
            } else {
                stderr.lines().last().unwrap_or(&stderr).to_string()
            };
            Err(GitError::new(kind, msg, stderr))
        }
    }

    /// Run git in `dir` with clean env and this `Gh`'s configured `git_bin` and `-c` overrides.
    async fn run_git(&self, dir: &Path, args: &[&str]) -> Result<String, GitError> {
        let mut c = tokio::process::Command::new(&self.git_bin);
        clear_git_env_tokio(&mut c);
        for (k, v) in &self.git {
            c.arg("-c").arg(format!("{k}={v}"));
        }
        c.args(args).current_dir(dir).kill_on_drop(true);
        let out = tokio::time::timeout(self.timeout, c.output())
            .await
            .map_err(|_| GitError::new(ErrorKind::Offline, "git 逾時", "git timed out"))?
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    GitError::new(ErrorKind::NoGit, "找不到 git，請先安裝 Git", e.to_string())
                } else {
                    GitError::new(ErrorKind::Other, e.to_string(), e.to_string())
                }
            })?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let kind = vcs::classify(&stderr);
            Err(GitError::new(
                kind,
                format!("git {}：{}", args.first().copied().unwrap_or(""), stderr.lines().last().unwrap_or("")),
                stderr,
            ))
        }
    }

    /// Accounts currently signed in to `github.com` via `gh`, active account first.
    pub async fn accounts(&self) -> Vec<String> {
        let q = format!(".hosts[\"{HOST}\"][] | select(.state == \"success\") | \"\\(.active) \\(.login)\"");
        let said = self.run(&["auth", "status", "--json", "hosts", "--jq", &q], None).await.unwrap_or_default();
        let mut list: Vec<(bool, String)> = said
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(a, n)| (a.trim() != "true", n.trim().to_string()))
            .filter(|(_, n)| !n.is_empty())
            .collect();
        list.sort();
        list.dedup_by(|a, b| a.1 == b.1);
        list.into_iter().map(|(_, n)| n).collect()
    }

    /// Fetch the ephemeral token for `account` from `gh` without switching the active account.
    pub async fn token(&self, account: &str) -> Result<String, GitError> {
        if !valid_github_name(account) {
            return Err(GitError::new(ErrorKind::Auth, format!("GitHub 帳號格式不對：{account}"), ""));
        }
        self.run(&["auth", "token", "--hostname", HOST, "--user", account], None)
            .await
            .map_err(|e| GitError::new(ErrorKind::Auth, format!("GitHub 帳號 {account} 尚未登入或無法取得憑證"), e.detail))
    }

    /// Per-repo git config entries that ask `gh` dynamically for `account`'s token on each git
    /// network call — no token is ever written into `.git/config`, and the global active `gh`
    /// account is untouched.
    pub fn credential_config(&self, account: &str) -> Vec<(String, String)> {
        let key = format!("credential.https://{HOST}.helper");
        let bin = self.bin.display().to_string().replace('\'', "'\\''");
        let helper = format!(
            "!f() {{ test \"$1\" = get && echo username={account} && echo \"password=$('{bin}' auth token --hostname {HOST} --user {account})\"; }}; f"
        );
        vec![(key.clone(), String::new()), (key, helper)]
    }

    /// Build a [`Repo`] configured with this `Gh`'s git overrides.
    pub fn repo(&self, dir: &Path) -> Repo {
        let mut r = Repo::new(dir);
        r.config = self.git.clone();
        r
    }

    /// Probe a forge HTTPS URL with zero credentials, zero prompts, and no user git config.
    async fn probe_anonymously(&self, https_url: &str) -> Visibility {
        let mut c = tokio::process::Command::new(&self.git_bin);
        clear_git_env_tokio(&mut c);
        for k in ["GIT_CONFIG_PARAMETERS", "GIT_CONFIG_COUNT", "SSH_ASKPASS"] {
            c.env_remove(k);
        }
        c.env("HOME", "/dev/null")
            .env("XDG_CONFIG_HOME", "/dev/null")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ASKPASS", "")
            .arg("-C")
            .arg("/")
            .arg("-c")
            .arg("credential.helper=");
        for (k, v) in &self.git {
            c.arg("-c").arg(format!("{k}={v}"));
        }
        c.args(["ls-remote", "--heads", "--", https_url]).kill_on_drop(true);

        let limit = self.timeout.min(Duration::from_secs(15));
        let Ok(Ok(out)) = tokio::time::timeout(limit, c.output()).await else {
            return Visibility::Offline;
        };
        if out.status.success() {
            return Visibility::Public;
        }
        let err = String::from_utf8_lossy(&out.stderr);
        classify_anonymous_probe_stderr(&err)
    }

    /// Determine remote visibility via `gh repo view --json visibility` (for GitHub remotes)
    /// with an anonymous `git ls-remote` fallback for GitHub / GitLab / Bitbucket.
    pub async fn remote_visibility(&self, url: &str, account: Option<&str>) -> Visibility {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Visibility::LocalOnly;
        }
        if let Some(slug) = github_slug(trimmed) {
            let token = match account.map(str::trim).filter(|s| !s.is_empty()) {
                Some(a) => self.token(a).await.ok(),
                None => None,
            };
            if let Ok(vis) = self.run(&["repo", "view", &slug, "--json", "visibility", "--jq", ".visibility"], token.as_deref()).await {
                if vis.eq_ignore_ascii_case("PUBLIC") {
                    return Visibility::Public;
                }
                if vis.eq_ignore_ascii_case("PRIVATE") || vis.eq_ignore_ascii_case("INTERNAL") {
                    return Visibility::Private;
                }
            }
        }
        if let Some(https_url) = forge_https_url(trimmed) {
            return self.probe_anonymously(&https_url).await;
        }
        Visibility::Offline
    }

    /// Create a brand-new private GitHub repository under `account`, verify that GitHub reports
    /// `PRIVATE`, initialize `dir` with `git init -b main` (never inheriting a parent worktree),
    /// attach `origin`, and set a local per-repo dynamic credential helper without storing tokens
    /// or switching the global `gh` account.
    pub async fn create_private_repo(&self, account: &str, owner_repo: &str, dir: &Path) -> Result<CreatedPrivateRepo, GitError> {
        if !valid_github_name(account) {
            return Err(GitError::new(ErrorKind::Auth, format!("GitHub 帳號格式不對：{account}"), ""));
        }
        let (owner, name) = owner_repo
            .trim()
            .split_once('/')
            .filter(|(o, n)| valid_github_name(o) && valid_github_name(n))
            .ok_or_else(|| GitError::new(ErrorKind::Other, "請使用「帳號/名稱」格式指定 repository", owner_repo))?;
        let slug = format!("{owner}/{name}");

        if local_only_marker(dir).is_some_and(|m| m.starts_with(dir)) {
            return Err(GitError::new(ErrorKind::LocalOnly, "這個資料夾標記為僅限本機（.lore-local-only），不可建立遠端 repo", ""));
        }

        std::fs::create_dir_all(dir).map_err(|e| GitError::new(ErrorKind::Other, format!("無法建立資料夾：{e}"), e.to_string()))?;

        let token = self.token(account).await?;

        // Refuse if already exists (especially if PUBLIC) before creating.
        match self.run(&["repo", "view", &slug, "--json", "visibility", "--jq", ".visibility"], Some(&token)).await {
            Ok(v) if v.eq_ignore_ascii_case("PUBLIC") => {
                return Err(GitError::new(ErrorKind::PublicRepo, format!("{slug} 是公開的 repository，拒絕使用"), v));
            }
            Ok(v) => {
                return Err(GitError::new(ErrorKind::Exists, format!("{slug} 已存在於 GitHub，請換一個名稱"), v));
            }
            Err(e) if is_repo_missing_err(&e.detail) => {
                self.run(&["repo", "create", &slug, "--private"], Some(&token))
                    .await
                    .map_err(|ce| GitError::new(ce.kind, format!("建立私人 repo 失敗：{}", ce.message), ce.detail))?;
            }
            Err(e) => {
                return Err(GitError::new(
                    if e.kind == ErrorKind::Auth { ErrorKind::Auth } else { ErrorKind::Offline },
                    format!("無法連線至 GitHub 確認 {slug}，沒有建立 repo"),
                    e.detail,
                ));
            }
        }

        // Hard re-verification: GitHub MUST confirm PRIVATE before binding local remote.
        let verified = self
            .run(&["repo", "view", &slug, "--json", "visibility", "--jq", ".visibility"], Some(&token))
            .await
            .map_err(|e| GitError::new(ErrorKind::Offline, "建立後無法確認 repo 為私人，已中止綁定", e.detail))?;
        if !verified.eq_ignore_ascii_case("PRIVATE") {
            return Err(GitError::new(
                ErrorKind::PublicRepo,
                format!("建立後驗證失敗：{slug} 可見度為 {verified}（非 PRIVATE），已中止綁定"),
                verified,
            ));
        }

        // Initialize its own .git worktree (never fall through to a parent repo like LoreForge).
        if !is_own_repo(dir) {
            self.run_git(dir, &["init", "--quiet", "-b", "main"]).await?;
        }

        // Write per-repo dynamic credential helper (no token stored; global gh account untouched).
        let cred = self.credential_config(account);
        let cred_key = &cred[0].0;
        let _ = self.run_git(dir, &["config", "--local", "--unset-all", cred_key]).await;
        for (k, v) in &cred {
            self.run_git(dir, &["config", "--local", "--add", k, v]).await?;
        }
        self.run_git(dir, &["config", "--local", ACCOUNT_CONFIG_KEY, account]).await?;

        let remote_url = format!("https://{HOST}/{slug}.git");
        let has_origin = self.run_git(dir, &["config", "--local", "--get", "remote.origin.url"]).await.is_ok();
        if has_origin {
            self.run_git(dir, &["remote", "set-url", "origin", &remote_url]).await?;
        } else {
            self.run_git(dir, &["remote", "add", "origin", &remote_url]).await?;
        }

        Ok(CreatedPrivateRepo {
            slug,
            remote_url,
            account: account.to_string(),
            visibility: Visibility::Private,
        })
    }

    /// Hard guard before writing or pushing a workspace repository:
    /// - Rejects directories that are not their own git repo (`ErrorKind::NotRepo`), preventing
    ///   accidental fall-through to a parent public repository such as LoreForge.
    /// - Allows pure local `.git` repos (no remotes configured) for local recording (`Visibility::LocalOnly`, `can_push: false`).
    /// - When any remote is configured, verifies EVERY remote:
    ///   - Unconditionally rejects `Visibility::Public` (`ErrorKind::PublicRepo`).
    ///   - Rejects `Visibility::Offline` (`ErrorKind::Offline`) so unverified pushes never happen.
    ///   - Returns `Ok(WritableAccess { visibility: Private, can_push: true, .. })` only when all remotes are confirmed `PRIVATE`.
    pub async fn ensure_private_writable(&self, dir: &Path, account: Option<&str>) -> Result<WritableAccess, GitError> {
        if !is_own_repo(dir) {
            return Err(GitError::new(
                ErrorKind::NotRepo,
                "這個資料夾不是獨立的 Git repository，禁止退回上層資料夾",
                dir.display().to_string(),
            ));
        }

        let remotes_raw = self.run_git(dir, &["remote"]).await.unwrap_or_default();
        let mut remote_names: Vec<String> = remotes_raw
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();

        if remote_names.is_empty() {
            return Ok(WritableAccess {
                visibility: Visibility::LocalOnly,
                can_push: false,
                can_record_locally: true,
                remote: None,
                slug: None,
            });
        }

        if let Some(m) = local_only_marker(dir) {
            return Err(GitError::new(
                ErrorKind::LocalOnly,
                "這個資料夾標記為僅限本機（.lore-local-only），不允許推送到遠端",
                m.display().to_string(),
            ));
        }

        // Inspect `origin` first for stable reporting.
        if let Some(pos) = remote_names.iter().position(|n| n == "origin") {
            let orig = remote_names.remove(pos);
            remote_names.insert(0, orig);
        }

        let effective_account = match account.map(str::trim).filter(|s| !s.is_empty()) {
            Some(a) => Some(a.to_string()),
            None => self
                .run_git(dir, &["config", "--local", "--get", ACCOUNT_CONFIG_KEY])
                .await
                .ok()
                .or_else(|| None),
        };
        let effective_account = match effective_account {
            Some(a) if !a.trim().is_empty() => Some(a.trim().to_string()),
            _ => self
                .run_git(dir, &["config", "--local", "--get", LEGACY_BACKUP_ACCOUNT_KEY])
                .await
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        };

        let mut origin_url: Option<String> = None;
        let mut origin_slug: Option<String> = None;

        for name in &remote_names {
            let url = match self.run_git(dir, &["config", "--local", "--get", &format!("remote.{name}.url")]).await {
                Ok(u) if !u.trim().is_empty() => u.trim().to_string(),
                _ => continue,
            };
            let clean = vcs::strip_credentials(&url);
            if name == "origin" || origin_url.is_none() {
                origin_url = Some(clean.clone());
                origin_slug = github_slug(&url);
            }
            match self.remote_visibility(&url, effective_account.as_deref()).await {
                Visibility::Private => {}
                Visibility::Public => {
                    return Err(GitError::new(
                        ErrorKind::PublicRepo,
                        "這個 Git repository 是公開的，禁止寫入或推送私人資料",
                        clean,
                    ));
                }
                Visibility::Offline => {
                    return Err(GitError::new(
                        ErrorKind::Offline,
                        "目前離線或無法確認遠端是否為私人 repository，已阻止推送",
                        clean,
                    ));
                }
                Visibility::LocalOnly => {}
            }
        }

        Ok(WritableAccess {
            visibility: Visibility::Private,
            can_push: true,
            can_record_locally: true,
            remote: origin_url,
            slug: origin_slug,
        })
    }
}

fn is_repo_missing_err(stderr: &str) -> bool {
    let e = stderr.to_ascii_lowercase();
    e.contains("could not resolve") || e.contains("http 404") || e.contains("not found")
}

fn classify_anonymous_probe_stderr(stderr: &str) -> Visibility {
    let e = stderr.to_ascii_lowercase();
    let is_private_signal = [
        "could not read username",
        "terminal prompts disabled",
        "authentication failed",
        "repository not found",
        "error: 401",
        "error: 403",
        "error: 404",
    ]
    .iter()
    .any(|m| e.contains(m))
        || (e.contains("repository") && e.contains("not found"));

    if is_private_signal {
        Visibility::Private
    } else {
        Visibility::Offline
    }
}

/// Convenience shortcut using [`Gh::default`].
pub async fn remote_visibility(url: &str, account: Option<&str>) -> Visibility {
    Gh::default().remote_visibility(url, account).await
}

/// Convenience shortcut using [`Gh::default`].
pub async fn ensure_private_writable(dir: &Path, account: Option<&str>) -> Result<WritableAccess, GitError> {
    Gh::default().ensure_private_writable(dir, account).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn write_exec(path: &Path, body: &str) {
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn git_sync(dir: &Path, args: &[&str]) {
        let mut c = std::process::Command::new("git");
        clear_git_env_std(&mut c);
        let status = c
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=ellrin", "-c", "user.email=ellrin@example.com", "-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    /// Fake `gh` supporting two accounts (`ellrin` active, `daidai` secondary) backed by a local bare-repo folder.
    fn fake_gh(root: &Path) -> Gh {
        let bin = root.join("fake-gh");
        let hub = root.join("hub");
        std::fs::create_dir_all(&hub).unwrap();
        let h = hub.display();
        write_exec(
            &bin,
            &format!(
                r#"#!/bin/sh
case "$1 $2" in
"auth status")
  printf 'false daidai\ntrue ellrin\n'
  ;;
"auth token")
  user=""
  for a; do user=$a; done
  case "$user" in
    ellrin|daidai) echo "tok-$user" ;;
    *) echo "not logged in" >&2; exit 1 ;;
  esac
  ;;
"repo view")
  slug="$3"
  if [ -f "{h}/$slug.offline" ]; then
    echo "error connecting to api.github.com" >&2
    exit 1
  fi
  if [ -f "{h}/$slug.vis" ]; then
    cat "{h}/$slug.vis"
  else
    echo "GraphQL: Could not resolve to a Repository with the name '$slug'." >&2
    exit 1
  fi
  ;;
"repo create")
  slug="$3"
  [ "$4" = "--private" ] || {{ echo "missing --private" >&2; exit 1; }}
  owner="${{slug%%/*}}"
  [ "$GH_TOKEN" = "tok-$owner" ] || {{ echo "wrong token for $owner" >&2; exit 1; }}
  mkdir -p "$(dirname "{h}/$slug.git")"
  git init -q --bare -b main "{h}/$slug.git"
  if [ -f "{h}/$slug.force_public" ]; then
    echo PUBLIC > "{h}/$slug.vis"
  else
    echo PRIVATE > "{h}/$slug.vis"
  fi
  ;;
*)
  echo "unexpected gh args: $*" >&2
  exit 1
  ;;
esac
"#
            ),
        );
        Gh {
            bin,
            git_bin: PathBuf::from("git"),
            git: vec![
                (format!("url.{h}/.insteadOf"), "https://github.com/".into()),
                ("user.name".into(), "ellrin".into()),
                ("user.email".into(), "ellrin@example.com".into()),
            ],
            timeout: Duration::from_secs(10),
        }
    }

    #[test]
    fn url_parsers_accept_valid_forges_and_reject_lookalikes() {
        assert_eq!(github_slug("https://github.com/ellrin/notes.git").as_deref(), Some("ellrin/notes"));
        assert_eq!(github_slug("git@github.com:ellrin/notes.git").as_deref(), Some("ellrin/notes"));
        assert_eq!(github_slug("ssh://git@github.com:22/ellrin/notes").as_deref(), Some("ellrin/notes"));
        assert_eq!(github_slug("https://evil-github.com/ellrin/notes.git"), None);
        assert_eq!(github_slug("https://github.com.evil.com/ellrin/notes.git"), None);
        assert_eq!(github_slug("/tmp/notes.git"), None);
        assert_eq!(github_slug("https://github.com/ellrin"), None);
        assert_eq!(github_slug("https://github.com/ellrin/a/b"), None);

        assert_eq!(forge_https_url("git@gitlab.com:ellrin/sub/proj.git").as_deref(), Some("https://gitlab.com/ellrin/sub/proj.git"));
        assert_eq!(forge_https_url("git@bitbucket.org:ellrin/proj.git").as_deref(), Some("https://bitbucket.org/ellrin/proj.git"));
        assert_eq!(forge_https_url("https://example.com/ellrin/proj.git"), None);
        assert_eq!(forge_https_url("/tmp/bare.git"), None);
    }

    #[test]
    fn own_repo_and_common_dir_never_match_parent_worktree() {
        let t = tempfile::tempdir().unwrap();
        let parent = t.path().join("LoreForge");
        let child_plain = parent.join("private/study-a");
        let child_own = parent.join("private/study-b");
        std::fs::create_dir_all(&child_plain).unwrap();
        std::fs::create_dir_all(&child_own).unwrap();

        git_sync(&parent, &["init", "-q", "-b", "main"]);
        std::fs::write(parent.join("README.md"), "root\n").unwrap();
        git_sync(&parent, &["add", "-A"]);
        git_sync(&parent, &["commit", "-q", "-m", "init parent"]);

        assert!(is_own_repo(&parent));
        assert!(git_common_dir(&parent).is_some());

        // Plain subfolder inside parent repo MUST NOT match parent!
        assert!(!is_own_repo(&child_plain));
        assert_eq!(git_common_dir(&child_plain), None);

        // Child with its own .git has a distinct common dir.
        git_sync(&child_own, &["init", "-q", "-b", "main"]);
        assert!(is_own_repo(&child_own));
        assert_ne!(git_common_dir(&child_own), git_common_dir(&parent));

        // Linked git worktree is its own worktree root AND shares git_common_dir with main repo.
        let wt = t.path().join("parent-wt");
        git_sync(&parent, &["worktree", "add", "-q", "-b", "wt-branch", wt.to_str().unwrap()]);
        assert!(is_own_repo(&wt));
        assert_eq!(git_common_dir(&wt), git_common_dir(&parent));
    }

    #[tokio::test]
    async fn gh_accounts_create_private_repo_and_reverify_private() {
        let t = tempfile::tempdir().unwrap();
        let gh = fake_gh(t.path());
        assert_eq!(gh.accounts().await, vec!["ellrin", "daidai"]);

        // Parent repo exists to prove create_private_repo initializes its OWN .git.
        let parent = t.path().join("LoreForge");
        std::fs::create_dir_all(&parent).unwrap();
        git_sync(&parent, &["init", "-q", "-b", "main"]);

        let work = parent.join("private/exp-1");
        let created = gh.create_private_repo("daidai", "daidai/exp-1-private", &work).await.unwrap();
        assert_eq!(created.slug, "daidai/exp-1-private");
        assert_eq!(created.account, "daidai");
        assert_eq!(created.visibility, Visibility::Private);
        assert!(is_own_repo(&work));
        assert_ne!(git_common_dir(&work), git_common_dir(&parent));

        let cfg = std::fs::read_to_string(work.join(".git/config")).unwrap();
        assert!(!cfg.contains("tok-daidai"), "token must never be written to .git/config");
        assert!(cfg.contains("auth token --hostname github.com --user daidai"), "dynamic per-repo helper configured: {cfg}");
        assert!(cfg.contains("lore"), "account recorded locally");

        // Guard confirms verified private writable.
        let access = gh.ensure_private_writable(&work, None).await.unwrap();
        assert_eq!(access.visibility, Visibility::Private);
        assert!(access.can_push && access.can_record_locally);
        assert_eq!(access.slug.as_deref(), Some("daidai/exp-1-private"));

        // If GitHub somehow leaves a newly created repo PUBLIC, re-verification MUST abort before setting origin.
        let bad_dir = t.path().join("bad-repo");
        std::fs::create_dir_all(t.path().join("hub/ellrin")).unwrap();
        std::fs::write(t.path().join("hub/ellrin/leaked.force_public"), "1").unwrap();
        let err = gh.create_private_repo("ellrin", "ellrin/leaked", &bad_dir).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::PublicRepo);
        assert!(!is_own_repo(&bad_dir), "aborted before binding local repo");
    }

    #[tokio::test]
    async fn ensure_private_writable_enforces_hard_guards() {
        let t = tempfile::tempdir().unwrap();
        let gh = fake_gh(t.path());
        std::fs::create_dir_all(t.path().join("hub/ellrin")).unwrap();

        // 1. Not own repo (subfolder inside parent git repo) -> rejected.
        let parent = t.path().join("parent");
        let sub = parent.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        git_sync(&parent, &["init", "-q", "-b", "main"]);
        let err = gh.ensure_private_writable(&sub, None).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotRepo);

        // 2. Pure local .git (no remote) -> allowed for local recording, can_push = false.
        let local = t.path().join("local-only");
        std::fs::create_dir_all(&local).unwrap();
        git_sync(&local, &["init", "-q", "-b", "main"]);
        let access = gh.ensure_private_writable(&local, None).await.unwrap();
        assert_eq!(access.visibility, Visibility::LocalOnly);
        assert!(!access.can_push && access.can_record_locally);

        // 3. Public remote -> unconditionally rejected.
        let pub_dir = t.path().join("pub-work");
        std::fs::create_dir_all(&pub_dir).unwrap();
        git_sync(&pub_dir, &["init", "-q", "-b", "main"]);
        git_sync(&pub_dir, &["remote", "add", "origin", "https://github.com/ellrin/open-demo.git"]);
        std::fs::write(t.path().join("hub/ellrin/open-demo.vis"), "PUBLIC\n").unwrap();
        let err = gh.ensure_private_writable(&pub_dir, Some("ellrin")).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::PublicRepo);

        // 3b. Multiple remotes: even if `origin` is PRIVATE, a secondary PUBLIC remote MUST be rejected.
        let dual_dir = t.path().join("dual-remote");
        std::fs::create_dir_all(&dual_dir).unwrap();
        git_sync(&dual_dir, &["init", "-q", "-b", "main"]);
        git_sync(&dual_dir, &["remote", "add", "origin", "https://github.com/ellrin/priv-main.git"]);
        git_sync(&dual_dir, &["remote", "add", "mirror", "https://github.com/ellrin/open-demo.git"]);
        std::fs::write(t.path().join("hub/ellrin/priv-main.vis"), "PRIVATE\n").unwrap();
        let err = gh.ensure_private_writable(&dual_dir, Some("ellrin")).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::PublicRepo);

        // 4. Offline / unverifiable remote -> push rejected with Offline.
        let off_dir = t.path().join("off-work");
        std::fs::create_dir_all(&off_dir).unwrap();
        git_sync(&off_dir, &["init", "-q", "-b", "main"]);
        git_sync(&off_dir, &["remote", "add", "origin", "https://github.com/ellrin/offline-repo.git"]);
        std::fs::write(t.path().join("hub/ellrin/offline-repo.offline"), "1").unwrap();
        // Also ensure anonymous probe fails with a network-like error using a fake git for the probe.
        let fake_git_off = t.path().join("git-offline");
        write_exec(
            &fake_git_off,
            r#"#!/bin/sh
for a; do
  if [ "$a" = "ls-remote" ]; then
    echo "fatal: unable to access 'https://github.com/': Could not resolve host: github.com" >&2
    exit 128
  fi
done
exec git "$@"
"#,
        );
        let mut gh_off = gh.clone();
        gh_off.git_bin = fake_git_off;
        let err = gh_off.ensure_private_writable(&off_dir, Some("ellrin")).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Offline);
    }

    #[tokio::test]
    async fn anonymous_ls_remote_fallback_classifies_public_private_and_offline() {
        let t = tempfile::tempdir().unwrap();
        let hub = t.path().join("hub");
        let pub_bare = hub.join("ellrin/pub-bare.git");
        std::fs::create_dir_all(&pub_bare).unwrap();
        git_sync(&pub_bare, &["init", "-q", "--bare", "-b", "main"]);

        // Missing gh binary forces fallback to anonymous git ls-remote.
        let gh_pub = Gh {
            bin: t.path().join("no-such-gh"),
            git_bin: PathBuf::from("git"),
            git: vec![(format!("url.{}/.insteadOf", hub.display()), "https://github.com/".into())],
            timeout: Duration::from_secs(10),
        };
        assert_eq!(
            gh_pub.remote_visibility("https://github.com/ellrin/pub-bare.git", None).await,
            Visibility::Public
        );

        // Fake git simulating 401/auth prompt -> Private, and DNS failure -> Offline.
        let git_priv = t.path().join("git-priv");
        write_exec(
            &git_priv,
            "#!/bin/sh\necho \"fatal: could not read Username for 'https://github.com': terminal prompts disabled\" >&2\nexit 128\n",
        );
        let gh_priv = Gh {
            bin: t.path().join("no-such-gh"),
            git_bin: git_priv,
            git: vec![],
            timeout: Duration::from_secs(10),
        };
        assert_eq!(
            gh_priv.remote_visibility("https://github.com/ellrin/secret.git", None).await,
            Visibility::Private
        );
        assert_eq!(
            gh_priv.remote_visibility("git@gitlab.com:ellrin/secret.git", None).await,
            Visibility::Private
        );

        let git_net = t.path().join("git-net");
        write_exec(
            &git_net,
            "#!/bin/sh\necho \"fatal: unable to access: Could not resolve host: github.com\" >&2\nexit 128\n",
        );
        let gh_net = Gh {
            bin: t.path().join("no-such-gh"),
            git_bin: git_net,
            git: vec![],
            timeout: Duration::from_secs(10),
        };
        assert_eq!(
            gh_net.remote_visibility("https://github.com/ellrin/any.git", None).await,
            Visibility::Offline
        );
        assert_eq!(gh_net.remote_visibility("", None).await, Visibility::LocalOnly);
    }
}
