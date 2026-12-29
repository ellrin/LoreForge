//! Offline integration tests for Phase 2: multi-repo bindings, PrivateWork vs read-only
//! PublicDemo isolation, in-app private repo creation via fake `gh`, and Git commit rollup
//! (LLM + deterministic fallback, idempotency, startup vs manual trigger).
//!
//! 100% offline: uses `tempfile::TempDir`, local git repos, fake `gh` shell script, and
//! `Models::scripted`. Never touches real GitHub, real SSH, or real `private/`.

mod common;

use axum::http::StatusCode;
use ch_crawl::{Crawler, Policy};
use ch_server::Deps;
use ch_server::llm::Models;
use common::{App, SharedHttp};
use lore_chron::lore::NoLore;
use lore_gitsync::Gh;
use lore_research::http::MockHttp;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

fn git(dir: &Path, args: &[&str], date: Option<&str>) {
    let mut cmd = Command::new("git");
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        cmd.env_remove(k);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .args([
            "-C",
            &dir.to_string_lossy(),
            "-c",
            "user.name=ellrin",
            "-c",
            "user.email=ellrin@example.com",
            "-c",
            "commit.gpgsign=false",
        ]);
    if let Some(d) = date {
        cmd.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
    }
    let out = cmd.args(args).output().unwrap();
    assert!(
        out.status.success(),
        "git {:?} in {} failed: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "--quiet", "-b", "main"], None);
}

fn commit_file(dir: &Path, rel: &str, content: &str, msg: &str, date: &str) {
    let full = dir.join(rel);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&full, content).unwrap();
    git(dir, &["add", rel], Some(date));
    git(dir, &["commit", "-q", "-m", msg], Some(date));
}

/// Build an offline fake `gh` CLI backed by a temp state directory (never calls real GitHub).
fn make_fake_gh(root: &Path) -> (PathBuf, Gh) {
    let state = root.join("gh-state");
    std::fs::create_dir_all(&state).unwrap();
    let script = root.join("fake-gh.sh");
    let body = format!(
        r#"#!/bin/sh
STATE="{state}"
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  printf 'true ellrin\nfalse daidai\n'
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "token" ]; then
  echo "ghp_fake_secret_token_never_written_to_config"
  exit 0
fi
if [ "$1" = "repo" ] && [ "$2" = "view" ]; then
  SLUG="$3"
  KEY="$(echo "$SLUG" | tr '/' '_')"
  if [ -f "$STATE/$KEY.vis" ]; then
    cat "$STATE/$KEY.vis"
    exit 0
  fi
  echo "GraphQL: Could not resolve to a Repository with the name '$SLUG'." >&2
  exit 1
fi
if [ "$1" = "repo" ] && [ "$2" = "create" ]; then
  SLUG="$3"
  KEY="$(echo "$SLUG" | tr '/' '_')"
  for arg in "$@"; do
    if [ "$arg" = "--private" ]; then
      echo "PRIVATE" > "$STATE/$KEY.vis"
      echo "https://github.com/$SLUG"
      exit 0
    fi
  done
  echo "PUBLIC" > "$STATE/$KEY.vis"
  exit 0
fi
echo "unexpected gh args: $*" >&2
exit 1
"#,
        state = state.display()
    );
    std::fs::write(&script, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let gh = Gh {
        bin: script,
        git_bin: PathBuf::from("git"),
        git: vec![],
        timeout: Duration::from_secs(10),
    };
    (state, gh)
}

fn app_with_gh(models: Models, gh: Gh) -> App {
    let dir = tempfile::tempdir().unwrap();
    let (data, cache, web) = (dir.path().join("data"), dir.path().join("cache"), dir.path().join("web"));
    let launch_agents = dir.path().join("LaunchAgents");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::create_dir_all(&launch_agents).unwrap();
    let http = Arc::new(MockHttp::new());
    let crawler = Crawler::new(Box::new(SharedHttp(http.clone())), &cache, Policy { min_gap: Duration::ZERO, ..Policy::default() });
    let deps = Deps { models: Arc::new(models), lore: Some(Box::new(NoLore)), crawler, launch_agents: Some(launch_agents.clone()), isolated: true };
    let shared = ch_server::state_with_gh(None, data, cache, web, deps, gh);
    App { router: ch_server::router(shared.clone()), shared, dir, http, launch_agents }
}

#[tokio::test]
async fn bindings_enforce_private_vs_public_isolation_and_no_local_paths_in_private_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let (gh_state, gh) = make_fake_gh(tmp.path());
    std::fs::write(gh_state.join("ellrin_pub-demo.vis"), "PUBLIC\n").unwrap();
    std::fs::write(gh_state.join("ellrin_priv-work.vis"), "PRIVATE\n").unwrap();

    let priv_dir = tmp.path().join("work-private");
    let pub_dir = tmp.path().join("demo-public");
    init_repo(&priv_dir);
    git(&priv_dir, &["remote", "add", "origin", "https://github.com/ellrin/priv-work.git"], None);
    init_repo(&pub_dir);
    git(&pub_dir, &["remote", "add", "origin", "https://github.com/ellrin/pub-demo.git"], None);

    let app = app_with_gh(Models::scripted(&[]), gh);
    let pid = app.new_project("機器人專案").await;

    // 1. Reject binding a PUBLIC remote as `private_work`.
    let (st, err) = app
        .put(
            &format!("/api/projects/{pid}/bindings"),
            json!({
                "repos": [{
                    "label": "誤綁公開倉庫",
                    "role": "private_work",
                    "account": "ellrin",
                    "path": pub_dir
                }],
                "apps": []
            }),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    assert!(err["error"].as_str().unwrap().contains("公開"), "{err}");

    // 2. Reject sharing the same git_common_dir between PrivateWork and PublicDemo.
    let (st, err) = app
        .put(
            &format!("/api/projects/{pid}/bindings"),
            json!({
                "repos": [
                    { "label": "私人", "role": "private_work", "account": "ellrin", "path": priv_dir },
                    { "label": "展示", "role": "public_demo", "path": priv_dir }
                ],
                "apps": []
            }),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    assert!(err["error"].as_str().unwrap().contains("共用"), "{err}");

    // 3. Valid multi-repo binding: PrivateWork + read-only PublicDemo + AppBinding.
    let (st, view) = app
        .put(
            &format!("/api/projects/{pid}/bindings"),
            json!({
                "repos": [
                    { "label": "核心開發", "role": "private_work", "account": "ellrin", "path": priv_dir, "auto_rollup": true },
                    { "label": "公開展示", "role": "public_demo", "path": pub_dir, "auto_rollup": true }
                ],
                "apps": [
                    { "app": "sc", "key": "deck-a", "title": "進度簡報", "subtitle": "2026-12", "url": "lore-sc://deck/deck-a", "added": "2026-12-10" }
                ]
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{view}");
    assert_eq!(view["repos"].as_array().unwrap().len(), 2);
    assert_eq!(view["repos"][0]["can_write"], true);
    assert_eq!(view["repos"][0]["remote_slug"], "ellrin/priv-work");
    assert_eq!(view["repos"][1]["can_write"], false);
    assert_eq!(view["repos"][1]["remote_slug"], "ellrin/pub-demo");
    assert_eq!(view["apps"].as_array().unwrap().len(), 1);

    // 4. Hard invariant: private/LoreChron/projects/<pid>/bindings.json stores ZERO machine-local paths.
    let raw = std::fs::read_to_string(app.dir.path().join(format!("data/projects/{pid}/bindings.json"))).unwrap();
    assert!(!raw.contains(&priv_dir.to_string_lossy().to_string()), "local path leaked into bindings.json: {raw}");
    assert!(!raw.contains(&pub_dir.to_string_lossy().to_string()), "local path leaked into bindings.json: {raw}");
    assert!(!raw.contains("/var/folders") && !raw.contains("/Users/"), "machine path leaked: {raw}");

    // 5. GET returns the joined view with local paths from Application Support cache.
    let (st, got) = app.get(&format!("/api/projects/{pid}/bindings")).await;
    assert_eq!(st, StatusCode::OK, "{got}");
    assert!(got["repos"][0]["local"]["path"].is_string());
    assert_eq!(got["repos"][1]["can_write"], false);
}

#[tokio::test]
async fn create_private_repo_in_app_binds_without_writing_tokens() {
    let tmp = tempfile::tempdir().unwrap();
    let (_gh_state, gh) = make_fake_gh(tmp.path());
    let app = app_with_gh(Models::scripted(&[]), gh);
    let pid = app.new_project("新實驗").await;

    // Accounts route lists fake gh accounts.
    let (st, accts) = app.get("/api/bindings/accounts").await;
    assert_eq!(st, StatusCode::OK, "{accts}");
    assert_eq!(accts["accounts"], json!(["ellrin", "daidai"]));

    let repo_dir = tmp.path().join("robot-notes");
    let (st, res) = app
        .post(
            &format!("/api/projects/{pid}/bindings/create-private-repo"),
            json!({
                "path": repo_dir,
                "name": "robot-notes",
                "account": "ellrin",
                "label": "實驗筆記"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(res["created"]["slug"], "ellrin/robot-notes");
    assert_eq!(res["created"]["visibility"], "private");
    assert_eq!(res["binding"]["role"], "private_work");
    assert_eq!(res["binding"]["remote_slug"], "ellrin/robot-notes");
    assert_eq!(res["view"]["repos"].as_array().unwrap().len(), 1);

    // Local git repo initialized with dynamic credential helper and ZERO token literals in .git/config.
    let cfg = std::fs::read_to_string(repo_dir.join(".git/config")).unwrap();
    assert!(cfg.contains("https://github.com/ellrin/robot-notes.git"), "{cfg}");
    assert!(cfg.contains("auth token --hostname github.com --user ellrin"), "{cfg}");
    assert!(!cfg.contains("ghp_fake_secret_token"), "token must never be written to .git/config: {cfg}");
}

#[tokio::test]
async fn git_sync_uses_llm_with_deterministic_fallback_and_idempotency() {
    let tmp = tempfile::tempdir().unwrap();
    let repo_a = tmp.path().join("repo-a");
    let repo_b = tmp.path().join("repo-b");
    init_repo(&repo_a);
    init_repo(&repo_b);
    commit_file(&repo_a, "src/sim.rs", "fn a(){}", "feat(sim): 加入機械臂運動學模擬", "2026-12-10T10:00:00+08:00");
    commit_file(&repo_a, "notes.txt", "x", "Sync: update 2 files", "2026-12-10T10:30:00+08:00");
    commit_file(&repo_b, "demo/index.html", "<h1>demo</h1>", "新增公開展示頁", "2026-12-11T09:00:00+08:00");

    // Part A: LLM rollup via ch-git-rollup on project sync.
    let llm_reply = r#"{"items":[{"date":"2026-12-10","text":"完成機械臂運動學模擬基礎實作","tags":["sim"]}]}"#;
    let app = common::app_with(Models::scripted(&[("ch-git-rollup", &[llm_reply][..])]));
    let pid = app.new_project("視覺控制").await;

    let (st, view) = app
        .put(
            &format!("/api/projects/{pid}/bindings"),
            json!({
                "repos": [
                    { "label": "模擬器", "role": "private_work", "path": repo_a, "auto_rollup": true },
                    { "label": "展示頁", "role": "public_demo", "path": repo_b, "auto_rollup": false }
                ],
                "apps": []
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{view}");

    // Startup auto-rollup (`force: false`) scans only `auto_rollup: true` repo (repo_a), filters Sync noise, uses LLM.
    let (st, rep) = app.post("/api/sync/git", json!({ "force": false })).await;
    assert_eq!(st, StatusCode::OK, "{rep}");
    assert_eq!(rep["repos_scanned"], 1, "{rep}");
    assert_eq!(rep["created"], 1, "{rep}");
    assert_eq!(rep["results"][0]["used_llm"], true);
    assert_eq!(rep["results"][0]["filtered_out"], 1);

    // Entry written directly to project entries with Origin::App and git ref, editable/deletable.
    let (st, entries) = app.get(&format!("/api/projects/{pid}/entries?from=2026-12-01&to=2026-12-31")).await;
    assert_eq!(st, StatusCode::OK, "{entries}");
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["origin"], "app");
    assert_eq!(entries[0]["text"], "完成機械臂運動學模擬基礎實作");
    assert!(entries[0]["refs"][0].as_str().unwrap().starts_with("git:rb_"));

    // Idempotent repeat: 0 new entries created.
    let (st, rep2) = app.post("/api/sync/git", json!({ "force": false })).await;
    assert_eq!(st, StatusCode::OK, "{rep2}");
    assert_eq!(rep2["created"], 0, "{rep2}");

    // Part B: Deterministic fallback when no LLM is available, plus manual `force: true` scanning repo_b (PublicDemo).
    let app_offline = common::app_with(Models::scripted(&[]));
    let pid2 = app_offline.new_project("離線整理").await;
    let (st, _) = app_offline
        .put(
            &format!("/api/projects/{pid2}/bindings"),
            json!({
                "repos": [
                    { "label": "展示頁", "role": "public_demo", "path": repo_b, "auto_rollup": false }
                ],
                "apps": []
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // Project manual 1-click「整理」(`POST /api/projects/{pid}/sync/git`, default force=true) scans PublicDemo read-only and falls back deterministically.
    let (st, rep3) = app_offline.post(&format!("/api/projects/{pid2}/sync/git"), json!({ "force": true })).await;
    assert_eq!(st, StatusCode::OK, "{rep3}");
    assert_eq!(rep3["created"], 1, "{rep3}");
    assert_eq!(rep3["results"][0]["used_llm"], false);
    let (_, entries2) = app_offline.get(&format!("/api/projects/{pid2}/entries?from=2026-12-01&to=2026-12-31")).await;
    assert_eq!(entries2.as_array().unwrap().len(), 1);
    assert!(entries2[0]["text"].as_str().unwrap().contains("新增公開展示頁"));
}
