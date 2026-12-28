//! 備份: the private repositories, their state, and one press that commits and pushes (lore-gitsync, with its
//! secret scan). Nothing is pushed unless GitHub says the repository is private.

use lore_gitsync::{Repo, SyncOptions};
use lore_home::Home;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Folder → what it holds. L-Echo's is left out: it has voices and music that are not the user's to upload.
const FOLDERS: &[(&str, &str)] = &[
    ("KnowledgeBase", "知識卡"),
    ("PaperComposer", "論文"),
    ("SlideComposer", "投影片"),
    ("shared", "共用設定"),
    ("LoreReader", "讀過的文獻"),
    ("LoreChron", "研究時程"),
    ("LoreCouncil", "會議"),
    ("LoreCourse", "課程"),
    ("LoreLab", "實驗"),
];

fn dir_of(home: &Home, id: &str) -> Option<PathBuf> {
    FOLDERS.iter().find(|(f, _)| *f == id)?;
    let d = if id == "shared" { home.shared_dir()? } else { home.app_dir(id)? };
    d.is_dir().then_some(d)
}

pub async fn list(home: &Home) -> Value {
    let mut out = Vec::new();
    for (id, name) in FOLDERS {
        let Some(dir) = dir_of(home, id) else { continue };
        // a folder inside another repository answers with that one's state
        if !dir.join(".git").exists() {
            out.push(json!({ "id": id, "name": name, "repo": false }));
            continue;
        }
        let r = Repo::new(&dir);
        let st = r.status().await;
        let last = r.git(&["log", "-1", "--format=%ct"]).await.ok().and_then(|s| s.trim().parse::<u64>().ok());
        out.push(json!({ "id": id, "name": name, "repo": st.repo, "remote": st.remote.is_some(), "waiting": st.changed.len(), "ahead": st.ahead, "last": last }));
    }
    Value::Array(out)
}

/// The GitHub account the computer is signed in with (`gh`); `None` when it is not.
pub async fn account() -> Option<String> {
    gh(&["api", "user", "--jq", ".login"]).await.ok()
}

async fn gh(args: &[&str]) -> Result<String, String> {
    let bin = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"].into_iter().find(|p| Path::new(p).exists()).unwrap_or("gh");
    let run = tokio::process::Command::new(bin).args(args).env("GH_PROMPT_DISABLED", "1").stdin(std::process::Stdio::null()).kill_on_drop(true).output();
    let o = tokio::time::timeout(Duration::from_secs(20), run).await.map_err(|_| "GitHub 沒有回應")?.map_err(|_| "找不到 gh")?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// `owner/name` of a github.com remote.
fn slug(remote: &str) -> Option<String> {
    let rest = remote.split_once("github.com").map(|(_, r)| r.trim_start_matches([':', '/']))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    (rest.split('/').count() == 2 && rest.split('/').all(|p| !p.is_empty())).then(|| rest.to_string())
}

pub async fn run(home: &Home, id: &str) -> Result<Value, String> {
    let dir = dir_of(home, id).filter(|d| d.join(".git").exists()).ok_or("這個資料夾還沒有備份的地方")?;
    let repo = Repo::new(&dir);
    let remote = repo.status().await.remote.ok_or("這個資料夾還沒連上 GitHub")?;
    let slug = slug(&remote).ok_or("只能備份到 GitHub 的私人 repo")?;
    // papers and notes: a repository that turned public must stop here, not after the push
    match gh(&["repo", "view", &slug, "--json", "visibility", "--jq", ".visibility"]).await {
        Ok(v) if v == "PRIVATE" => {}
        Ok(_) => return Err("這個 repo 是公開的，沒有上傳".into()),
        Err(_) => return Err("確認不了這個 repo 是不是私人的，沒有上傳。先在終端機執行 gh auth login".into()),
    }
    // the same commit message L-Paper writes for this folder
    let group_roots = if id == "PaperComposer" { vec!["papers".into()] } else { vec![] };
    let r = repo.sync(&SyncOptions { group_roots, ..Default::default() }).await.map_err(|e| e.message)?;
    Ok(json!({ "pushed": r.pushed, "pulled": r.pulled }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_github_repository_has_a_slug() {
        assert_eq!(slug("https://github.com/ellrin/notes.git").as_deref(), Some("ellrin/notes"));
        assert_eq!(slug("git@github.com:ellrin/notes.git").as_deref(), Some("ellrin/notes"));
        assert_eq!(slug("/tmp/notes.git"), None);
        assert_eq!(slug("https://github.com/ellrin"), None);
    }

    #[tokio::test]
    async fn folders_are_told_apart_and_nothing_is_pushed_elsewhere() {
        let d = tempfile::tempdir().unwrap();
        for f in ["LoreEcho", "LoreChron", "PaperComposer"] {
            std::fs::create_dir_all(d.path().join("private").join(f)).unwrap();
        }
        let r = Repo::new(d.path().join("private/PaperComposer"));
        r.git(&["init", "-q"]).await.unwrap();
        r.git(&["remote", "add", "origin", "/tmp/nowhere.git"]).await.unwrap();
        std::fs::write(d.path().join("private/PaperComposer/a.txt"), "a").unwrap();
        let home = Home::at(d.path());
        let l = list(&home).await;
        assert_eq!(l.as_array().unwrap().len(), 2, "L-Echo's folder is not offered: {l}");
        assert_eq!((l[0]["id"].as_str(), l[0]["waiting"].as_u64()), (Some("PaperComposer"), Some(1)));
        assert_eq!(l[1]["repo"], false);
        assert!(run(&home, "PaperComposer").await.unwrap_err().contains("GitHub"));
        assert!(run(&home, "LoreEcho").await.is_err() && run(&home, "../x").await.is_err());
        assert_eq!(r.status().await.changed.len(), 1, "a refused backup commits nothing");
    }
}
