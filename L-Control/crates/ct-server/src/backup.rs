//! 備份: the private repositories, their state, and one press that commits and pushes (lore-gitsync, with its
//! secret scan). Nothing is pushed unless GitHub says the repository is private.

use lore_gitsync::{Repo, SyncOptions};
use lore_home::Home;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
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
        out.push(json!({ "id": id, "name": name, "repo": st.repo, "remote": origin(&r).await, "account": r.git(&["config", "--local", "--get", ACCOUNT]).await.ok(), "waiting": st.changed.len(),
            // a branch that was never pushed has no upstream to be ahead of
            "ahead": if st.upstream { st.ahead } else { 1 }, "last": last }));
    }
    Value::Array(out)
}

/// `gh`, asked as one of the accounts it is signed in with. Backups never switch the account of the whole
/// computer: other repositories (the public LoreForge among them) are pushed with it.
#[derive(Clone)]
pub struct Gh {
    pub bin: PathBuf,
    /// Extra git `-c key=value` (tests point github.com at a folder).
    pub git: Vec<(String, String)>,
}

impl Default for Gh {
    fn default() -> Gh {
        let bin = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"].into_iter().map(PathBuf::from).find(|p| p.exists()).unwrap_or_else(|| "gh".into());
        Gh { bin, git: vec![] }
    }
}

const HOST: &str = "github.com";
pub const LOGIN_PAGE: &str = "https://github.com/login/device";

impl Gh {
    fn command(&self, args: &[&str], token: Option<&str>) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(&self.bin);
        c.args(args).env("GH_PROMPT_DISABLED", "1").stdin(Stdio::null()).kill_on_drop(true);
        if let Some(t) = token {
            c.env("GH_TOKEN", t);
        }
        c
    }

    async fn run(&self, args: &[&str], token: Option<&str>) -> Result<String, String> {
        let o = tokio::time::timeout(Duration::from_secs(20), self.command(args, token).output()).await.map_err(|_| "GitHub 沒有回應")?.map_err(|_| "找不到 gh，先安裝 GitHub CLI")?;
        if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    }

    /// The accounts signed in on this computer, the active one first.
    pub async fn accounts(&self) -> Vec<String> {
        let q = format!(".hosts[\"{HOST}\"][] | select(.state == \"success\") | \"\\(.active) \\(.login)\"");
        let said = self.run(&["auth", "status", "--json", "hosts", "--jq", &q], None).await.unwrap_or_default();
        let mut l: Vec<(bool, String)> = said.lines().filter_map(|l| l.split_once(' ')).map(|(a, n)| (a != "true", n.to_string())).collect();
        l.sort();
        l.into_iter().map(|(_, n)| n).collect()
    }

    async fn token(&self, account: &str) -> Result<String, String> {
        if !valid(account) {
            return Err("GitHub 帳號不對".into());
        }
        self.run(&["auth", "token", "--hostname", HOST, "--user", account], None).await.map_err(|_| format!("{account} 還沒登入"))
    }

    /// Start a sign-in in the browser: the code to type there. When it is done the account that was active is active again.
    pub async fn login(&self) -> Result<Value, String> {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let before = self.accounts().await.into_iter().next();
        let mut c = self.command(&["auth", "login", "--web", "--hostname", HOST, "--git-protocol", "https", "--skip-ssh-key"], None);
        let mut child = c.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|_| "找不到 gh，先安裝 GitHub CLI")?;
        let mut lines = BufReader::new(child.stderr.take().ok_or("GitHub 沒有回應")?).lines();
        let code = tokio::time::timeout(Duration::from_secs(20), async {
            while let Ok(Some(l)) = lines.next_line().await {
                if let Some(c) = one_time_code(&l) {
                    return Some(c);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
        .ok_or("GitHub 沒有回應")?;
        let me = self.clone();
        tokio::spawn(async move {
            // the code is good for 15 minutes; the pipe is read on, or gh would stop at a full one
            let done = tokio::time::timeout(Duration::from_secs(900), async {
                while let Ok(Some(_)) = lines.next_line().await {}
                child.wait().await
            });
            if done.await.is_ok_and(|r| r.is_ok_and(|s| s.success()))
                && let Some(b) = before
            {
                let _ = me.run(&["auth", "switch", "--hostname", HOST, "--user", &b], None).await;
            }
        });
        Ok(json!({ "code": code, "url": LOGIN_PAGE }))
    }

    /// The git settings that make one folder use one account: the token is asked from gh each time, never written down.
    fn credential(&self, account: &str) -> Vec<(String, String)> {
        let key = format!("credential.https://{HOST}");
        let helper = format!("!f() {{ test \"$1\" = get && echo username={account} && echo \"password=$('{}' auth token --hostname {HOST} --user {account})\"; }}; f", self.bin.display());
        vec![(format!("{key}.helper"), String::new()), (format!("{key}.helper"), helper)]
    }

    fn repo(&self, dir: &Path) -> Repo {
        let mut r = Repo::new(dir);
        r.config = self.git.clone();
        r
    }
}

/// `ABCD-1234` in what gh prints.
fn one_time_code(line: &str) -> Option<String> {
    let ok = |w: &&str| w.len() == 9 && w.char_indices().all(|(i, c)| if i == 4 { c == '-' } else { c.is_ascii_uppercase() || c.is_ascii_digit() });
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).find(ok).map(str::to_string)
}

/// A GitHub account or repository name: it goes into a git setting that a shell reads.
fn valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && !name.starts_with(['-', '.']) && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

const ACCOUNT: &str = "lore.backup-account";

/// Where a folder is backed up from now on. The repository is made when the account has none of that name; one that is
/// public, holds something else, or is another folder's is refused. The old one stays on GitHub, and the folder keeps
/// using it until the new one has everything.
pub async fn bind(home: &Home, gh: &Gh, id: &str, account: &str, to: &str) -> Result<Value, String> {
    let dir = dir_of(home, id).ok_or("沒有這個資料夾")?;
    if lore_gitsync::local_only_marker(&dir).is_some_and(|m| m.starts_with(&dir)) {
        return Err("這個資料夾只能留在這台電腦".into());
    }
    let (owner, name) = to.trim().split_once('/').filter(|(o, n)| valid(o) && valid(n)).ok_or("寫成 帳號/名稱")?;
    let to = format!("{owner}/{name}");
    for (other, label) in FOLDERS.iter().filter(|(f, _)| *f != id) {
        let Some(d) = dir_of(home, other).filter(|d| d.join(".git").exists()) else { continue };
        if origin(&gh.repo(&d)).await.is_some_and(|s| s.eq_ignore_ascii_case(&to)) {
            return Err(format!("這個 repo 已經放了{label}"));
        }
    }
    let token = gh.token(account).await?;
    match gh.run(&["repo", "view", &to, "--json", "visibility", "--jq", ".visibility"], Some(&token)).await {
        Ok(v) if v == "PRIVATE" => {}
        Ok(_) => return Err("這個 repo 是公開的，換一個".into()),
        Err(e) if e.contains("Could not resolve") && owner.eq_ignore_ascii_case(account) => {
            gh.run(&["repo", "create", &to, "--private"], Some(&token)).await.map_err(|e| format!("建立不了 repo：{e}"))?;
        }
        Err(e) if e.contains("Could not resolve") => return Err(format!("{account} 看不到這個 repo")),
        Err(_) => return Err("GitHub 沒有回應，沒有更動".into()),
    }
    let mut repo = gh.repo(&dir);
    // its own .git: the folder may sit inside another work tree, whose state git would answer with
    if !dir.join(".git").exists() {
        repo.git(&["init", "--quiet", "-b", "main"]).await.map_err(|e| e.message)?;
    }
    if repo.git(&["rev-parse", "--verify", "-q", "HEAD"]).await.is_err() {
        // nothing to push yet: the first commit, with its secret scan, while no remote is set (a sync would push it to the old one)
        let old = repo.git(&["config", "--local", "--get", "remote.origin.url"]).await.ok();
        if old.is_some() {
            repo.git(&["remote", "remove", "origin"]).await.map_err(|e| e.message)?;
        }
        let first = repo.sync(&options(id)).await;
        if let Some(u) = old {
            repo.git(&["remote", "add", "origin", &u]).await.map_err(|e| e.message)?;
        }
        first.map_err(|e| e.message)?;
        if repo.git(&["rev-parse", "--verify", "-q", "HEAD"]).await.is_err() {
            return Err("這個資料夾是空的".into());
        }
    }
    let credential = gh.credential(account);
    repo.config.extend(credential.clone());
    let done = take_over(&repo, &format!("https://{HOST}/{to}.git")).await;
    if let Err(e) = done {
        let _ = repo.git(&["remote", "remove", NEXT]).await;
        return Err(e);
    }
    let key = &credential[0].0;
    let repo = gh.repo(&dir);
    let _ = repo.git(&["config", "--local", "--unset-all", key]).await;
    for (k, v) in &credential {
        repo.git(&["config", "--local", "--add", k, v]).await.map_err(|e| e.message)?;
    }
    repo.git(&["config", "--local", ACCOUNT, account]).await.map_err(|e| e.message)?;
    run(home, gh, id).await
}

const NEXT: &str = "lore-next";

/// Push everything to the new place first; only then does it become `origin`.
async fn take_over(repo: &Repo, url: &str) -> Result<(), String> {
    let said = |e: lore_gitsync::GitError| e.message;
    let _ = repo.git(&["remote", "remove", NEXT]).await;
    repo.git(&["remote", "add", NEXT, url]).await.map_err(said)?;
    repo.git(&["fetch", "--quiet", NEXT]).await.map_err(said)?;
    let branch = repo.git(&["symbolic-ref", "--short", "HEAD"]).await.map_err(said)?;
    let theirs = repo.git(&["for-each-ref", "--format=%(refname)", &format!("refs/remotes/{NEXT}")]).await.map_err(said)?;
    let mine = format!("refs/remotes/{NEXT}/{branch}");
    let known = theirs.lines().any(|r| r == mine) && repo.git(&["merge-base", "HEAD", &mine]).await.is_ok();
    if !theirs.trim().is_empty() && !known {
        return Err("這個 repo 裡已經有別的東西，換一個".into());
    }
    repo.git(&["push", "-q", NEXT, &format!("HEAD:refs/heads/{branch}")]).await.map_err(|_| if known { "這個 repo 裡有這台電腦沒有的修改，換一個" } else { "上傳不了，沒有更動。看一下網路和帳號" }.to_string())?;
    let _ = repo.git(&["remote", "remove", "origin"]).await;
    repo.git(&["remote", "rename", NEXT, "origin"]).await.map_err(said)?;
    repo.git(&["branch", "--quiet", "--set-upstream-to", &format!("origin/{branch}")]).await.map_err(said)?;
    Ok(())
}

/// The same commit message L-Paper writes for its folder.
fn options(id: &str) -> SyncOptions {
    SyncOptions { group_roots: if id == "PaperComposer" { vec!["papers".into()] } else { vec![] }, ..Default::default() }
}

/// `owner/name` of the folder's own `origin` (`git remote get-url` would rewrite it).
async fn origin(repo: &Repo) -> Option<String> {
    slug(&repo.git(&["config", "--local", "--get", "remote.origin.url"]).await.ok()?)
}

/// `owner/name` of a github.com remote.
fn slug(remote: &str) -> Option<String> {
    let (before, after) = remote.split_once("github.com")?;
    // a lookalike host (evil-github.com) must not pass for github.com
    if !(before.ends_with("://") || before.ends_with('@')) {
        return None;
    }
    let rest = after.strip_prefix('/').or_else(|| after.strip_prefix(':'))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    (rest.split('/').count() == 2 && rest.split('/').all(|p| !p.is_empty())).then(|| rest.to_string())
}

pub async fn run(home: &Home, gh: &Gh, id: &str) -> Result<Value, String> {
    let dir = dir_of(home, id).filter(|d| d.join(".git").exists()).ok_or("這個資料夾還沒有備份的地方")?;
    let repo = gh.repo(&dir);
    let slug = origin(&repo).await.ok_or("只能備份到 GitHub 的私人 repo")?;
    let token = match repo.git(&["config", "--local", "--get", ACCOUNT]).await {
        Ok(a) => Some(gh.token(&a).await?),
        Err(_) => None,
    };
    // papers and notes: a repository that turned public must stop here, not after the push
    match gh.run(&["repo", "view", &slug, "--json", "visibility", "--jq", ".visibility"], token.as_deref()).await {
        Ok(v) if v == "PRIVATE" => {}
        Ok(_) => return Err("這個 repo 是公開的，沒有上傳".into()),
        Err(_) => return Err("確認不了這個 repo 是不是私人的，沒有上傳。看一下 GitHub 帳號還在不在".into()),
    }
    let r = repo.sync(&options(id)).await.map_err(|e| e.message)?;
    Ok(json!({ "pushed": r.pushed, "pulled": r.pulled }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_github_repository_has_a_slug() {
        assert_eq!(slug("https://github.com/ellrin/notes.git").as_deref(), Some("ellrin/notes"));
        assert_eq!(slug("git@github.com:ellrin/notes.git").as_deref(), Some("ellrin/notes"));
        assert_eq!(slug("https://evil-github.com/ellrin/notes.git"), None);
        assert_eq!(slug("https://github.com.evil.com/ellrin/notes.git"), None);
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
        assert!(run(&home, &Gh::default(), "PaperComposer").await.unwrap_err().contains("GitHub"));
        assert!(run(&home, &Gh::default(), "LoreEcho").await.is_err() && run(&home, &Gh::default(), "../x").await.is_err());
        assert_eq!(r.status().await.changed.len(), 1, "a refused backup commits nothing");
    }

    /// A `gh` that knows two accounts and keeps "GitHub" in a folder.
    fn fake(d: &Path) -> Gh {
        use std::os::unix::fs::PermissionsExt;
        let (bin, hub) = (d.join("gh"), d.join("hub"));
        std::fs::create_dir_all(&hub).unwrap();
        let h = hub.display();
        std::fs::write(&bin, format!(r#"#!/bin/sh
case "$1 $2" in
"auth status") printf 'false daidai\ntrue ellrin\n' ;;
"auth token") for a; do n=$a; done; case $n in ellrin|daidai) echo "t-$n" ;; *) exit 1 ;; esac ;;
"repo view") if [ -d "{h}/$3.git" ]; then cat "{h}/$3.vis"; else echo "Could not resolve to a Repository" >&2; exit 1; fi ;;
"repo create") [ "$4" = --private ] && [ "$GH_TOKEN" = "t-${{3%%/*}}" ] || exit 1; git init -q --bare -b main "{h}/$3.git"; echo PRIVATE > "{h}/$3.vis" ;;
*) exit 1 ;;
esac
"#)).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        Gh { bin, git: vec![(format!("url.{h}/.insteadOf"), "https://github.com/".into()), ("user.name".into(), "ellrin".into()), ("user.email".into(), "ellrin@example.com".into())] }
    }

    #[tokio::test]
    async fn a_folder_moves_to_another_account_and_only_after_everything_is_there() {
        let d = tempfile::tempdir().unwrap();
        let (home, gh) = (Home::at(d.path()), fake(d.path()));
        // the private folder sits inside another work tree, as it does in LoreForge
        Repo::new(d.path()).git(&["init", "-q"]).await.unwrap();
        for f in ["LoreChron", "LoreLab"] {
            std::fs::create_dir_all(d.path().join("private").join(f)).unwrap();
            std::fs::write(d.path().join("private").join(f).join("a.txt"), f).unwrap();
        }
        let dir = d.path().join("private/LoreChron");
        let hub = |r: &str, a: &[&str]| { let o = std::process::Command::new("git").arg("-C").arg(d.path().join("hub").join(r)).args(a).output().unwrap(); String::from_utf8_lossy(&o.stdout).trim().to_string() };
        let at = || async { origin(&Repo::new(&dir)).await.unwrap() };
        assert_eq!(gh.accounts().await, ["ellrin", "daidai"], "the active one first");

        bind(&home, &gh, "LoreChron", "ellrin", "ellrin/LoreChron-private").await.unwrap();
        assert_eq!(hub("ellrin/LoreChron-private.git", &["show", "main:a.txt"]), "LoreChron");
        assert_eq!(at().await, "ellrin/LoreChron-private");

        std::fs::write(dir.join("b.txt"), "b").unwrap();
        bind(&home, &gh, "LoreChron", "daidai", "daidai/LoreChron-private").await.unwrap();
        assert_eq!(hub("daidai/LoreChron-private.git", &["rev-list", "--count", "main"]), "2", "the history and what was waiting");
        assert_eq!(hub("ellrin/LoreChron-private.git", &["rev-list", "--count", "main"]), "1", "the old one is left as it was");
        let r = Repo::new(&dir);
        let st = r.status().await;
        assert_eq!((st.upstream, st.ahead, st.changed.len()), (true, 0, 0));
        assert_eq!(r.git(&["config", "--local", "--get", ACCOUNT]).await.unwrap(), "daidai");
        assert!(!std::fs::read_to_string(dir.join(".git/config")).unwrap().contains("t-daidai"), "no token in the folder");

        // a folder with an origin and no commit yet, and an empty one
        let lab = Repo::new(d.path().join("private/LoreLab"));
        lab.git(&["init", "-q", "-b", "main"]).await.unwrap();
        lab.git(&["remote", "add", "origin", "https://github.com/ellrin/old.git"]).await.unwrap();
        bind(&home, &gh, "LoreLab", "daidai", "daidai/lab").await.unwrap();
        assert_eq!(hub("daidai/lab.git", &["show", "main:a.txt"]), "LoreLab");
        std::fs::create_dir_all(d.path().join("private/LoreCourse")).unwrap();
        assert!(bind(&home, &gh, "LoreCourse", "ellrin", "ellrin/c").await.unwrap_err().contains("空的"));

        // refused: public, another folder's, something else inside, not signed in, a name a shell would read
        std::fs::create_dir_all(d.path().join("hub/ellrin/open.git")).unwrap();
        std::fs::write(d.path().join("hub/ellrin/open.vis"), "PUBLIC").unwrap();
        bind(&home, &gh, "LoreLab", "ellrin", "ellrin/LoreLab-private").await.unwrap();
        for (id, who, to, why) in [
            ("LoreChron", "ellrin", "ellrin/open", "公開"),
            ("LoreChron", "ellrin", "ellrin/LoreLab-private", "已經放了實驗"),
            ("LoreLab", "ellrin", "ellrin/LoreChron-private", "別的東西"),
            ("LoreChron", "nobody", "nobody/x", "還沒登入"),
            ("LoreChron", "ellrin", "daidai/none", "看不到"),
            ("LoreChron", "ellrin", "ellrin/a b;c", "帳號/名稱"),
            ("LoreEcho", "ellrin", "ellrin/echo", "沒有這個資料夾"),
        ] {
            let e = bind(&home, &gh, id, who, to).await.unwrap_err();
            assert!(e.contains(why), "{to}: {e}");
        }
        assert_eq!(at().await, "daidai/LoreChron-private", "a refusal changes nothing");
        assert!(r.git(&["remote"]).await.unwrap().lines().eq(["origin"]));
    }

    #[test]
    fn the_code_to_type_is_found() {
        assert_eq!(one_time_code("! One-time code (AB12-CD34) copied to clipboard").as_deref(), Some("AB12-CD34"));
        assert_eq!(one_time_code("! First copy your one-time code: AB12-CD34").as_deref(), Some("AB12-CD34"));
        assert_eq!(one_time_code("Open this URL to continue in your web browser"), None);
    }
}
