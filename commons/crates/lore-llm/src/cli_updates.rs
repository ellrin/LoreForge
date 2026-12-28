//! Is there a newer CLI (Claude Code, Codex, Antigravity)? What every app knows about it is one file in
//! the cache folder (`cli-updates.json`, wipeable), so eleven apps ask the registry once a day together.
//!
//! - [`Registry`] / [`Npm`]: the newest published version. Nothing but the package's name is sent.
//! - [`using`]: every call of a CLI leaves its time here; an automatic update waits until no app has
//!   used that CLI for [`QUIET`] seconds, so a paper is not finished by another model than it began with.
//! - [`Lock`]: one app at a time checks and updates.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FILE: &str = "cli-updates.json";
/// The CLIs an update button exists for.
pub const CLIS: [&str; 3] = ["claude", "codex", "agy"];
/// A check is good for a day.
pub const MAX_AGE: u64 = 24 * 3600;
/// Seconds without a call before an automatic update may run.
pub const QUIET: u64 = 15 * 60;
/// A lock older than this belongs to an app that died.
const LOCK_AGE: u64 = 15 * 60;

/// The npm package that carries a CLI's version; Antigravity publishes none.
pub fn package(cli: &str) -> Option<&'static str> {
    match cli {
        "claude" => Some("@anthropic-ai/claude-code"),
        "codex" => Some("@openai/codex"),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct One {
    /// Installed, as it said at the last check.
    pub version: String,
    pub latest: String,
    /// The last automatic update: when it ran, the versions, why it failed.
    pub ran: u64,
    pub before: String,
    pub after: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// An app still has to tell the author about it.
    pub tell: bool,
}

impl One {
    pub fn newer(&self) -> bool {
        newer(&self.latest, &self.version)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    pub checked: u64,
    pub clis: BTreeMap<String, One>,
}

impl Known {
    pub fn load(file: &Path) -> Known {
        std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = file.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, file)
    }
}

/// `2.1.358` is newer than `2.1.316`; a version that does not read as numbers is never newer.
pub fn newer(latest: &str, installed: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u64>().ok()).collect::<Option<Vec<_>>>();
    matches!((parts(latest), parts(installed)), (Some(a), Some(b)) if a > b)
}

pub fn default_path() -> Option<PathBuf> {
    lore_home::ports::cache_dir().map(|d| d.join(FILE))
}

fn now() -> u64 {
    crate::agy::now()
}

fn mark(dir: &Path, cli: &str) -> PathBuf {
    dir.join(format!("cli-used-{cli}"))
}

/// A call of a CLI: in use until it is dropped (at most `limit`, when the app dies meanwhile).
/// Each call has its own file, so a short one that ends does not free the CLI under a longer one.
pub struct Using {
    cli: &'static str,
    /// The folder and this call's file; `None`: no cache folder (failure changes nothing for the call).
    at: Option<(PathBuf, PathBuf)>,
}

pub fn using(cli: &'static str, limit: Duration) -> Using {
    match lore_home::ports::cache_dir().filter(|_| !cfg!(test)) {
        Some(d) => using_in(&d, cli, limit),
        None => Using { cli, at: None },
    }
}

pub fn using_in(dir: &Path, cli: &'static str, limit: Duration) -> Using {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let own = dir.join(format!("cli-used-{cli}-{}-{n}", std::process::id()));
    let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&own, (now() + limit.as_secs()).to_string()));
    Using { cli, at: Some((dir.into(), own)) }
}

impl Drop for Using {
    fn drop(&mut self) {
        if let Some((dir, own)) = &self.at {
            used_in(dir, self.cli, now());
            let _ = std::fs::remove_file(own);
        }
    }
}

pub fn used_in(dir: &Path, cli: &str, at: u64) {
    let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(mark(dir, cli), at.to_string()));
}

/// No app called `cli` in the last [`QUIET`] seconds, and no call is running.
pub fn quiet(dir: &Path, cli: &str) -> bool {
    let (last, calls) = (mark(dir, cli), format!("cli-used-{cli}-"));
    let mut quiet = true;
    for p in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        let call = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&calls));
        if !call && p != last {
            continue;
        }
        let at = std::fs::read_to_string(&p).ok().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
        if now().saturating_sub(at) < QUIET {
            quiet = false;
        } else if call {
            let _ = std::fs::remove_file(&p); // of an app that died
        }
    }
    quiet
}

/// Held while one app checks or updates; gone when dropped.
pub struct Lock(PathBuf);

impl Lock {
    pub fn take(dir: &Path) -> Option<Lock> {
        let p = dir.join("cli-updates.lock");
        std::fs::create_dir_all(dir).ok()?;
        let old = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > LOCK_AGE);
        if old {
            let _ = std::fs::remove_file(&p);
        }
        std::fs::OpenOptions::new().write(true).create_new(true).open(&p).ok().map(|_| Lock(p))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[async_trait]
pub trait Registry: Send + Sync {
    async fn latest(&self, package: &str) -> Result<String, String>;
}

/// The public npm registry.
pub struct Npm(pub String);

impl Default for Npm {
    fn default() -> Self {
        Npm("https://registry.npmjs.org".into())
    }
}

#[async_trait]
impl Registry for Npm {
    async fn latest(&self, package: &str) -> Result<String, String> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().map_err(|e| e.to_string())?;
        let r = http.get(format!("{}/{package}/latest", self.0)).send().await.map_err(|e| e.without_url().to_string())?;
        let v: serde_json::Value = r.error_for_status().map_err(|e| e.without_url().to_string())?.json().await.map_err(|e| e.without_url().to_string())?;
        v["version"].as_str().map(String::from).ok_or_else(|| "沒有版本號".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("2.1.358", "2.1.316") && newer("0.180.0", "0.179.0") && newer("2.10.0", "2.9.9"));
        assert!(!newer("2.1.316", "2.1.316") && !newer("2.1.0", "2.1.316") && !newer("", "1.0.0") && !newer("1.0.0-beta", "0.9.0") && !newer("1.0.0", ""));
    }

    #[test]
    fn a_cli_in_use_is_not_quiet_and_one_app_holds_the_lock() {
        let d = tempfile::tempdir().unwrap();
        assert!(quiet(d.path(), "claude"), "never used");
        used_in(d.path(), "claude", now() + 600);
        assert!(!quiet(d.path(), "claude") && quiet(d.path(), "codex"), "a long call is still running");
        used_in(d.path(), "claude", now());
        assert!(!quiet(d.path(), "claude"), "just used");
        used_in(d.path(), "claude", now() - QUIET);
        assert!(quiet(d.path(), "claude"));
        // two calls at once: the short one ends, the long one still holds the CLI
        let long = using_in(d.path(), "claude", Duration::from_secs(7200));
        drop(using_in(d.path(), "claude", Duration::from_secs(60)));
        used_in(d.path(), "claude", now() - QUIET);
        assert!(!quiet(d.path(), "claude") && quiet(d.path(), "codex"), "the long call still runs");
        drop(long);
        assert!(!quiet(d.path(), "claude"), "just used");
        used_in(d.path(), "claude", now() - QUIET);
        assert!(quiet(d.path(), "claude"));
        std::fs::write(d.path().join("cli-used-claude-1-1"), (now() - QUIET).to_string()).unwrap();
        assert!(quiet(d.path(), "claude") && !d.path().join("cli-used-claude-1-1").exists(), "of an app that died");
        let one = Lock::take(d.path());
        assert!(one.is_some() && Lock::take(d.path()).is_none());
        drop(one);
        assert!(Lock::take(d.path()).is_some());
    }

    #[tokio::test]
    async fn npm_answers_the_newest_version() {
        use axum::{Json, Router, routing::get};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let app = Router::new().route("/@openai/codex/latest", get(|| async { Json(serde_json::json!({ "version": "0.180.0" })) }));
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let npm = Npm(format!("http://{addr}"));
        assert_eq!(npm.latest(package("codex").unwrap()).await.unwrap(), "0.180.0");
        assert!(npm.latest("nothing").await.is_err() && package("agy").is_none());
    }
}
