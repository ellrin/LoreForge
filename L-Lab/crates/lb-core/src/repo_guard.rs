//! Strict single-folder Private Repo guard for L-Lab studies.
//!
//! Hard invariant: every L-Lab study owns one `work_dir`. Version control and
//! L-Chron repo binding MUST NEVER fall through to an ancestor git repository
//! (such as a public parent repo), MUST reject any `PUBLIC` remote unconditionally,
//! and MUST block `git push` when offline and visibility cannot be verified.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoVisibility {
    /// Pure local `.git` with no remote attached.
    LocalOnly,
    /// Verified private remote repository.
    Private,
    /// Verified public remote repository — strictly forbidden in L-Lab.
    Public,
    /// Remote exists, but visibility could not be verified (e.g. offline).
    Offline,
}

impl RepoVisibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalOnly => "local_only",
            Self::Private => "private",
            Self::Public => "public",
            Self::Offline => "offline",
        }
    }
}

/// True ONLY when `dir` itself is the root of its own git worktree (`.git` dir or file at `dir`).
/// Never matches a parent directory's `.git`, preventing accidental fallthrough into a parent public repo.
pub fn is_own_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// True when `dir` is inside a git repository owned by an ancestor directory (not `dir` itself).
pub fn is_inside_parent_repo(dir: &Path) -> bool {
    if is_own_repo(dir) {
        return false;
    }
    dir.ancestors().skip(1).any(|a| a.join(".git").exists())
}

/// Extract `owner/repo` from common GitHub HTTPS/SSH remote URLs.
pub fn parse_github_slug(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))
        .or_else(|| trimmed.strip_prefix("git@github.com:"))?;
    let clean = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = clean.split('/');
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    if owner.is_empty() || repo.is_empty() || parts.next().is_some() {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

/// What kind of operation is being gated by the L-Lab single-folder private repo guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardOp {
    /// Local commit / snapshot inside the study folder.
    Commit,
    /// Pushing to a remote repository.
    Push,
    /// Linking the study's git repository to L-Chron.
    LinkChron,
}

/// Enforce L-Lab's strict single-folder Private Repo policy.
///
/// Rules:
/// 1. Never allow a study folder to fall through to a parent git repo (`inside_parent_repo`).
/// 2. Pure local `.git` (`LocalOnly`, no remote) is allowed for `Commit` and `LinkChron`,
///    but cannot `Push` (no remote).
/// 3. Any remote confirmed as `Public` is unconditionally rejected for all operations.
/// 4. If `Offline`, `Push` is blocked (visibility unconfirmed), while local `Commit` stays allowed.
pub fn check_policy(
    own_repo: bool,
    inside_parent_repo: bool,
    has_remote: bool,
    visibility: RepoVisibility,
    op: GuardOp,
) -> Result<(), String> {
    if !own_repo {
        if inside_parent_repo {
            return Err("安全防護：此研究資料夾位於上層 Git 儲存庫內，L-Lab 禁止共用上層儲存庫（避免誤推到上層公開庫）。請為此研究資料夾建立獨立私人版本庫。".into());
        }
        return Err("此研究資料夾尚未建立獨立 Git 版本庫。請先建立私人版本庫或在本機初始化。".into());
    }

    if !has_remote || visibility == RepoVisibility::LocalOnly {
        return match op {
            GuardOp::Push => Err("此研究資料夾目前為純本機版本庫（尚未設定遠端私人儲存庫），無法推送。".into()),
            GuardOp::Commit | GuardOp::LinkChron => Ok(()),
        };
    }

    match visibility {
        RepoVisibility::Public => Err(
            "安全防護：此資料夾的遠端儲存庫為公開（PUBLIC），L-Lab 禁止將公開儲存庫用於實驗版控或綁定 L-Chron。請改用私人儲存庫（Private）或純本機版本庫。".into(),
        ),
        RepoVisibility::Offline => match op {
            GuardOp::Push => Err(
                "目前離線，無法確認遠端儲存庫是否為私人（Private），已禁止推送；本機快照仍可照常儲存。".into(),
            ),
            GuardOp::LinkChron => Err(
                "目前離線，無法確認遠端儲存庫是否為私人（Private），請連線後再綁定遠端庫（純本機版本庫不需連線）。".into(),
            ),
            GuardOp::Commit => Ok(()),
        },
        RepoVisibility::Private | RepoVisibility::LocalOnly => Ok(()),
    }
}

/// Parse `gh repo view --json visibility` stdout (`{"visibility":"PRIVATE"}` or `PRIVATE`).
pub fn parse_gh_visibility(stdout: &str) -> Option<RepoVisibility> {
    let trimmed = stdout.trim();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(vis) = v.get("visibility").and_then(|x| x.as_str()) {
            return match vis.to_ascii_uppercase().as_str() {
                "PRIVATE" | "INTERNAL" => Some(RepoVisibility::Private),
                "PUBLIC" => Some(RepoVisibility::Public),
                _ => None,
            };
        }
    }
    match trimmed.to_ascii_uppercase().as_str() {
        "PRIVATE" | "INTERNAL" => Some(RepoVisibility::Private),
        "PUBLIC" => Some(RepoVisibility::Public),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_parent_repo_fallthrough() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        let child = dir.path().join("study-sub");
        std::fs::create_dir(&child).unwrap();

        assert!(is_own_repo(dir.path()));
        assert!(!is_own_repo(&child));
        assert!(is_inside_parent_repo(&child));
        assert!(!is_inside_parent_repo(dir.path()));

        let err = check_policy(false, true, false, RepoVisibility::LocalOnly, GuardOp::Commit).unwrap_err();
        assert!(err.contains("上層 Git 儲存庫"), "{err}");
        let err_push = check_policy(false, true, true, RepoVisibility::Private, GuardOp::Push).unwrap_err();
        assert!(err_push.contains("上層 Git 儲存庫"), "{err_push}");
    }

    #[test]
    fn enforces_private_only_and_offline_push_block() {
        // Pure local .git: commit & Chron link OK, push rejected.
        assert!(check_policy(true, false, false, RepoVisibility::LocalOnly, GuardOp::Commit).is_ok());
        assert!(check_policy(true, false, false, RepoVisibility::LocalOnly, GuardOp::LinkChron).is_ok());
        assert!(check_policy(true, false, false, RepoVisibility::LocalOnly, GuardOp::Push).is_err());

        // Private remote: everything OK.
        for op in [GuardOp::Commit, GuardOp::Push, GuardOp::LinkChron] {
            assert!(check_policy(true, false, true, RepoVisibility::Private, op).is_ok());
        }

        // Public remote: unconditionally rejected for all operations.
        for op in [GuardOp::Commit, GuardOp::Push, GuardOp::LinkChron] {
            let err = check_policy(true, false, true, RepoVisibility::Public, op).unwrap_err();
            assert!(err.contains("PUBLIC") || err.contains("公開"), "{err}");
        }

        // Offline remote: local commit OK, push & remote Chron link blocked.
        assert!(check_policy(true, false, true, RepoVisibility::Offline, GuardOp::Commit).is_ok());
        let err_push = check_policy(true, false, true, RepoVisibility::Offline, GuardOp::Push).unwrap_err();
        assert!(err_push.contains("離線"), "{err_push}");
        let err_link = check_policy(true, false, true, RepoVisibility::Offline, GuardOp::LinkChron).unwrap_err();
        assert!(err_link.contains("離線"), "{err_link}");
    }

    #[test]
    fn parses_github_slugs_and_visibility() {
        assert_eq!(parse_github_slug("https://github.com/ellrin/seg-exp.git").as_deref(), Some("ellrin/seg-exp"));
        assert_eq!(parse_github_slug("git@github.com:ellrin/seg-exp.git").as_deref(), Some("ellrin/seg-exp"));
        assert_eq!(parse_github_slug("ssh://git@github.com/ellrin/seg-exp").as_deref(), Some("ellrin/seg-exp"));
        assert_eq!(parse_github_slug("/tmp/bare.git"), None);

        assert_eq!(parse_gh_visibility(r#"{"visibility":"PRIVATE"}"#), Some(RepoVisibility::Private));
        assert_eq!(parse_gh_visibility(r#"{"visibility":"PUBLIC"}"#), Some(RepoVisibility::Public));
        assert_eq!(parse_gh_visibility("PRIVATE\n"), Some(RepoVisibility::Private));
        assert_eq!(parse_gh_visibility("PUBLIC"), Some(RepoVisibility::Public));
        assert_eq!(parse_gh_visibility("error"), None);
    }
}
