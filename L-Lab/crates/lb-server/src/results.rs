//! The results of a study, brought from its hosts when the author opens it.
//!
//! | route | what |
//! |---|---|
//! | `POST /api/studies/{sid}/results/sync` | → [`ResultSync`] |
//! | `GET /api/studies/{sid}/runs/{rid}/files` | `[ResultFile]` |
//! | `GET /api/studies/{sid}/runs/{rid}/file?path=` | the bytes, only of a file that is here |
//!
//! A host keeps one git repository per study (`~/.lorelab/results/<study>`, written when a job ends);
//! `<local_dir>/results/<study>/<host>` is its read-only mirror here: only fetched, never pushed.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Component, Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use lb_core::jobs::valid_id;
use lb_core::remote::{ResultFile, ResultSync};
use lb_core::store::validate_id;
use lb_core::types::*;
use lb_ssh::{SystemHostBackend, shell_quote, shell_quote_path};
use serde::Deserialize;

use crate::{ApiError, Res, Shared, find_host, research};

/// Where `lb-ssh` keeps jobs and their results on a host.
const HOST_BASE: &str = "~/.lorelab";
const HOST_LIMIT: Duration = Duration::from_secs(60);
/// Only runs with a job of ours leave results (the others are typed in by hand).
const JOB_PREFIX: &str = "lab_";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/studies/{sid}/results/sync", post(sync))
        .route("/api/studies/{sid}/runs/{rid}/files", get(files))
        .route("/api/studies/{sid}/runs/{rid}/file", get(file))
}

fn job_of(run: &RunRecord) -> Option<&str> {
    run.tmux_session.as_deref().filter(|j| j.starts_with(JOB_PREFIX) && valid_id(j))
}

// ───────────────────────────── sync ─────────────────────────────

async fn sync(State(s): State<Shared>, Path(sid): Path<String>) -> Res<ResultSync> {
    if s.mock_mode {
        s.store.load_study(&sid)?;
        return Ok(Json(ResultSync { at: Utc::now().to_rfc3339(), problems: vec!["示範模式不連主機，結果沒有同步".into()], ..Default::default() }));
    }
    // its own task: a page closed meanwhile must not cut the copy off halfway
    let task = tokio::spawn(bring(s, sid, HOST_BASE.into()));
    task.await.map_err(|e| ApiError::internal(format!("同步到一半出錯：{e}。請再按一次")))?.map(Json)
}

/// One sync of a study at a time: two would write the same copy.
fn lock_of(copy: PathBuf) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Mutex<()>>>> = Mutex::new(BTreeMap::new());
    LOCKS.lock().unwrap_or_else(|e| e.into_inner()).entry(copy).or_default().clone()
}

/// A run as its host knows it.
#[derive(Clone)]
struct Job {
    run: String,
    /// What the author calls it.
    label: String,
}

#[derive(Default)]
struct Brought {
    commit: String,
    runs: Vec<String>,
    problems: Vec<String>,
}

async fn bring(s: Shared, sid: String, base: String) -> Result<ResultSync, ApiError> {
    s.store.load_study(&sid)?;
    let root = s.store.local_dir.join("results").join(&sid);
    let lock = lock_of(root.clone());
    let _one = lock.lock().await;
    let mut hosts: BTreeMap<String, BTreeMap<String, Job>> = BTreeMap::new();
    for exp in s.store.load_study(&sid)?.experiments {
        for run in &exp.runs {
            if let Some(job) = job_of(run) {
                let job_of_host = Job { run: run.id.clone(), label: format!("{}（seed {}）", exp.id, run.seed) };
                hosts.entry(run.host_id.clone()).or_default().insert(job.into(), job_of_host);
            }
        }
    }
    let mut out = ResultSync::default();
    let mut set = tokio::task::JoinSet::new();
    for (id, jobs) in hosts {
        let Some(host) = find_host(&s, &id).ok().filter(|_| validate_id(&id).is_ok()) else {
            out.problems.push(format!("找不到主機「{id}」，它的結果沒有同步；請把主機加回來"));
            continue;
        };
        let (s, sid, base, copy) = (s.clone(), sid.clone(), base.clone(), root.join(&id));
        set.spawn(async move {
            let got = tokio::time::timeout(HOST_LIMIT, one_host(&s, &host, &sid, &base, &jobs, &copy)).await.unwrap_or_else(|_| Brought {
                problems: vec![format!("「{}」超過 60 秒沒同步完，確認網路後再按一次", host.name)],
                ..Default::default()
            });
            (id, got)
        });
    }
    let mut done = BTreeMap::new();
    while let Some(res) = set.join_next().await {
        match res {
            Ok((id, got)) => {
                done.insert(id, got);
            }
            Err(e) => out.problems.push(format!("有一台主機同步出錯：{e}。請再按一次")),
        }
    }
    let mut commits = vec![];
    for got in done.into_values() {
        commits.push(got.commit);
        out.runs.extend(got.runs);
        out.problems.extend(got.problems);
    }
    commits.retain(|c| !c.is_empty());
    out.commit = commits.join(" ");

    // after the files: what ended on a host is written down, the way a refresh of the page does it
    let waiting = s.store.load_study(&sid)?.experiments.iter().flat_map(|e| &e.runs).any(|r| r.status == RunStatus::Running && job_of(r).is_some());
    if waiting && let Err(e) = research::refresh_all(&s, &research::at(s.chron_dir.as_deref())).await {
        out.problems.push(format!("執行狀態沒有更新：{}。請重新整理", e.message));
    }
    out.at = Utc::now().to_rfc3339();
    Ok(out)
}

/// Asks a host what it has: whether the study's repository has a commit, and which ended jobs never
/// got into it. A job that has just ended is given a moment to finish collecting.
fn probe<'a>(base: &str, study: &str, jobs: impl Iterator<Item = &'a String>) -> String {
    let jobs: Vec<String> = jobs.map(|j| shell_quote(j)).collect();
    format!(
        "B={base}\n\
         end=$(($(date +%s) + 15))\n\
         for j in {jobs}; do\n\
         D=$B/jobs/$j\n\
         [ -f \"$D/results.study\" ] && [ -f \"$D/exit\" ] || continue\n\
         while [ ! -f \"$D/collected\" ] && [ ! -f \"$D/results.err\" ] && [ \"$(date +%s)\" -lt \"$end\" ] && kill -0 \"$(cat \"$D/pid\" 2>/dev/null)\" 2>/dev/null; do\n\
         sleep 0.1 2>/dev/null || sleep 1\n\
         done\n\
         if [ -f \"$D/results.err\" ]; then printf '__ERR__ %s %s\\n' \"$j\" \"$(grep -v '^$' \"$D/results.err\" | head -n 1)\"\n\
         elif [ -f \"$D/collected\" ]; then :\n\
         elif kill -0 \"$(cat \"$D/pid\" 2>/dev/null)\" 2>/dev/null; then echo \"__WAIT__ $j\"\n\
         else echo \"__CUT__ $j\"; fi\n\
         done\n\
         R=$B/results/{study}\n\
         if [ -f \"$R/.git/refs/heads/main\" ] || grep -q ' refs/heads/main$' \"$R/.git/packed-refs\" 2>/dev/null; then echo __REPO__; fi\n\
         true\n",
        base = shell_quote_path(base),
        jobs = jobs.join(" "),
        study = shell_quote(study),
    )
}

/// Text from a host, made fit for one line of a message.
fn one_line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(160).collect::<String>().trim().to_string()
}

async fn one_host(s: &Shared, host: &HostConfig, study: &str, base: &str, jobs: &BTreeMap<String, Job>, copy: &FsPath) -> Brought {
    let mut got = Brought::default();
    let name = &host.name;
    let script = probe(base, study, jobs.keys());
    // the login shell there may not be sh
    let script = if host.kind == HostKind::LocalMac { script } else { format!("sh -c {}", shell_quote(&script)) };
    let seen = match s.hosts_backend.exec_command(host, None, &script).await {
        Ok((0, out, _)) => Ok(out),
        Ok((code, _, err)) => Err(format!("{}（exit {code}）", one_line(err.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("")))),
        Err(e) => Err(e),
    };
    let seen = match seen {
        Ok(out) => out,
        Err(e) => {
            got.problems.push(format!("連不上「{name}」，它的結果沒有同步：{e}。確認主機開著再按一次"));
            return got;
        }
    };
    let mut repo = false;
    for line in seen.lines() {
        let mut words = line.splitn(3, ' ');
        let kind = words.next().unwrap_or("");
        if kind == "__REPO__" {
            repo = true;
            continue;
        }
        let Some((id, job)) = words.next().and_then(|id| jobs.get_key_value(id)) else {
            continue;
        };
        let (label, there) = (&job.label, format!("{base}/jobs/{id}"));
        got.problems.push(match kind {
            "__ERR__" => format!("「{name}」的 {label} 結果沒收進來：{}。檔案還在主機的 {there}", one_line(words.next().unwrap_or(""))),
            "__WAIT__" => format!("「{name}」還在整理 {label} 的結果，等一下再按一次"),
            "__CUT__" => format!("「{name}」整理 {label} 的結果時被打斷，請到主機的 {there} 取檔案"),
            _ => continue,
        });
    }
    // no repository yet: nothing has ended there, which is not a problem
    if !repo {
        return got;
    }
    let (ssh, url) = SystemHostBackend::default().git_source(host, &format!("{base}/results/{study}"));
    match mirror(copy, ssh.as_deref(), &url).await {
        Ok((commit, new)) => {
            got.commit = commit;
            got.runs = new.iter().filter_map(|id| jobs.get(id)).map(|j| j.run.clone()).collect();
        }
        Err(e) => got.problems.push(format!("「{name}」的結果沒有拿回來：{e}。請再按一次")),
    }
    got
}

/// One git command on the mirror, never on a repository around it. The host wrote what is in there, so
/// no config, hook or link of it may act on this Mac.
async fn git(copy: &FsPath, ssh: Option<&str>, args: &[&str]) -> Result<String, String> {
    let with = |flag: &str, path: PathBuf| {
        let mut a = OsString::from(flag);
        a.push(path);
        a
    };
    let mut cmd = tokio::process::Command::new("git");
    cmd.arg(with("--git-dir=", copy.join(".git"))).arg(with("--work-tree=", copy.to_path_buf()));
    for set in ["core.symlinks=false", "core.hooksPath=/dev/null", "core.autocrlf=false", "core.fsmonitor=false", "core.protectHFS=true", "transfer.fsckObjects=true"] {
        cmd.args(["-c", set]);
    }
    cmd.args(args).current_dir(copy).stdin(std::process::Stdio::null()).kill_on_drop(true);
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_SSH_COMMAND"] {
        cmd.env_remove(var);
    }
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
    if let Some(ssh) = ssh {
        cmd.env("GIT_SSH_COMMAND", ssh);
    }
    let out = cmd.output().await.map_err(|e| format!("這台 Mac 跑不了 git（{e}），請先安裝：xcode-select --install"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let lines = || err.lines().filter(|l| !l.trim().is_empty() && !l.starts_with("Warning:") && !l.starts_with("hint:"));
    Err(one_line(lines().find(|l| l.starts_with("fatal:") || l.starts_with("error:")).or_else(|| lines().next_back()).unwrap_or("git 失敗")))
}

/// The job folders a commit holds.
async fn jobs_in(copy: &FsPath, commit: &str) -> Result<BTreeSet<String>, String> {
    let out = git(copy, None, &["ls-tree", "-d", "--name-only", commit, "runs/"]).await?;
    Ok(out.lines().filter_map(|l| l.strip_prefix("runs/")).map(str::to_string).collect())
}

/// Moves the mirror to what the host has: (its commit, the jobs that are new here).
async fn mirror(copy: &FsPath, ssh: Option<&str>, url: &str) -> Result<(String, BTreeSet<String>), String> {
    std::fs::create_dir_all(copy).map_err(|e| format!("這台 Mac 建不了結果資料夾（{e}），請檢查磁碟空間和權限"))?;
    if !copy.join(".git/HEAD").exists() {
        git(copy, None, &["init", "-q"]).await?;
        git(copy, None, &["symbolic-ref", "HEAD", "refs/heads/main"]).await?;
    }
    // a sync cut off by the time limit leaves its lock behind
    for lock in ["index.lock", "HEAD.lock", "refs/heads/main.lock"] {
        let _ = std::fs::remove_file(copy.join(".git").join(lock));
    }
    let before = match git(copy, None, &["rev-parse", "-q", "--verify", "HEAD"]).await {
        Ok(old) => jobs_in(copy, &old).await?,
        Err(_) => BTreeSet::new(),
    };
    git(copy, ssh, &["fetch", "-q", "--no-tags", "--no-recurse-submodules", "--", url, "refs/heads/main"]).await?;
    git(copy, None, &["reset", "-q", "--hard", "FETCH_HEAD"]).await?;
    let commit = git(copy, None, &["rev-parse", "HEAD"]).await?;
    let new = jobs_in(copy, &commit).await?.difference(&before).cloned().collect();
    Ok((commit, new))
}

// ───────────────────────────── the files of a run ─────────────────────────────

/// (the mirror of the run's host, the run's folder in it); `None` = a run typed in by hand.
fn run_folder(s: &Shared, sid: &str, rid: &str) -> Result<Option<(PathBuf, PathBuf)>, ApiError> {
    let run = s
        .store
        .load_study(sid)?
        .experiments
        .into_iter()
        .flat_map(|e| e.runs)
        .find(|r| r.id == rid)
        .ok_or_else(|| ApiError::not_found(format!("找不到這次執行 {rid}")))?;
    let Some(job) = job_of(&run).filter(|_| validate_id(&run.host_id).is_ok()) else {
        return Ok(None);
    };
    let copy = s.store.local_dir.join("results").join(sid).join(&run.host_id);
    let folder = copy.join("runs").join(job);
    Ok(Some((copy, folder)))
}

/// `path` with its links followed, only when it is still inside `within`.
fn inside(path: &FsPath, within: &FsPath) -> Option<PathBuf> {
    let (path, within) = (path.canonicalize().ok()?, within.canonicalize().ok()?);
    path.starts_with(&within).then_some(path)
}

fn walk(dir: &FsPath, prefix: &str, out: &mut Vec<ResultFile>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        // `file_type` does not follow links: a link is neither listed nor entered
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(&entry.path(), &format!("{name}/"), out),
            Ok(t) if t.is_file() && name != "big.tsv" => {
                out.push(ResultFile { path: name, bytes: entry.metadata().map_or(0, |m| m.len()), here: true, there: String::new() });
            }
            _ => {}
        }
    }
}

/// What stayed on the host (`big.tsv`: path, bytes, where).
fn left_there(folder: &FsPath) -> Vec<ResultFile> {
    let raw = inside(&folder.join("big.tsv"), folder).and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    String::from_utf8_lossy(&raw)
        .lines()
        .filter_map(|line| {
            let mut f = line.splitn(3, '\t');
            let (path, bytes, there) = (f.next()?, f.next()?.parse().ok()?, f.next()?);
            Some(ResultFile { path: path.into(), bytes, here: false, there: there.into() })
        })
        .collect()
}

async fn files(State(s): State<Shared>, Path((sid, rid)): Path<(String, String)>) -> Res<Vec<ResultFile>> {
    let mut out = vec![];
    if let Some((copy, folder)) = run_folder(&s, &sid, &rid)?
        && let Some(folder) = inside(&folder, &copy)
    {
        walk(&folder, "", &mut out);
        out.extend(left_there(&folder));
        out.sort_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(Json(out))
}

/// Only pictures, PDF and JSON keep their type: a page or a drawing from a host is shown as text, so
/// nothing in it runs.
fn content_type(path: &FsPath) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "" | "txt" | "log" | "csv" | "tsv" | "md" | "yaml" | "yml" | "toml" | "jsonl" | "ini" | "cfg" | "py" | "sh" | "html" | "htm" | "xhtml" | "xml" | "svg" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
}

async fn file(State(s): State<Shared>, Path((sid, rid)): Path<(String, String)>, Query(q): Query<FileQuery>) -> Result<Response, ApiError> {
    let rel = FsPath::new(&q.path);
    if q.path.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(ApiError::bad("這個檔案路徑不能用，請從檔案清單點開"));
    }
    let missing = || ApiError::not_found("這台 Mac 沒有這個檔案，按同步後再開");
    let (copy, folder) = run_folder(&s, &sid, &rid)?.ok_or_else(missing)?;
    let folder = inside(&folder, &copy).ok_or_else(missing)?;
    let Some(path) = inside(&folder.join(rel), &folder).filter(|p| p.is_file()) else {
        return Err(match left_there(&folder).into_iter().find(|f| f.path == q.path) {
            Some(f) => ApiError::not_found(format!("這個檔案太大沒有帶回來，在主機的 {}", f.there)),
            None => missing(),
        });
    };
    let bytes = std::fs::read(&path).map_err(|e| ApiError::internal(format!("檔案讀不出來（{e}），請再同步一次")))?;
    Ok(([(header::CONTENT_TYPE, content_type(rel)), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use lb_core::jobs::JobSpec;

    const SID: &str = "study_t";

    /// A study whose hosts are a temp folder of this Mac ("mac") and one that cannot be reached ("off").
    struct T {
        dir: tempfile::TempDir,
        s: Shared,
        socket: String,
        base: String,
    }

    impl T {
        /// `runs`: (run id, host id); each is running, its job named `lab_<run>`.
        fn new(name: &str, runs: &[(&str, &str)]) -> T {
            let dir = tempfile::tempdir().unwrap();
            let d = dir.path();
            let socket = format!("lab-sync-{name}-{}", std::process::id());
            let base = d.join("host").to_string_lossy().into_owned();
            let shared = crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap();
            let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
            st.mock_mode = false;
            st.hosts_backend = Arc::new(SystemHostBackend::with_ssh_dir(d.join("ssh")).with_jobs(format!("{base}/jobs"), &socket));

            let mut b = st.store.load_study("study_seg_bench").unwrap();
            for other in st.store.list_studies().unwrap() {
                st.store.delete_study(&other.id).unwrap();
            }
            let template = b.experiments[0].runs[0].clone();
            (b.study.id, b.study.chron_project_id) = (SID.into(), None);
            b.experiments.truncate(1);
            b.experiments[0].runs = runs
                .iter()
                .map(|(run, host)| RunRecord {
                    id: run.to_string(),
                    host_id: host.to_string(),
                    status: RunStatus::Running,
                    tmux_session: Some(format!("lab_{run}")),
                    ended_at: None,
                    anomaly: None,
                    ..template.clone()
                })
                .collect();
            st.store.save_study(&b).unwrap();

            let sample = lb_core::fake::sample_hosts();
            let mac = HostConfig { id: "mac".into(), name: "這台".into(), kind: HostKind::LocalMac, ..sample[0].clone() };
            // no address: the backend refuses before anything leaves this machine
            let off = HostConfig { id: "off".into(), name: "關著的".into(), kind: HostKind::GpuServer, address: String::new(), ..sample[1].clone() };
            st.store.save_hosts(&[mac, off]).unwrap();
            T { s: Arc::new(st), socket, base, dir }
        }
        async fn sync(&self) -> ResultSync {
            bring(self.s.clone(), SID.into(), self.base.clone()).await.ok().unwrap()
        }
        fn run(&self, id: &str) -> RunRecord {
            self.s.store.load_study(SID).unwrap().experiments[0].runs.iter().find(|r| r.id == id).unwrap().clone()
        }
        fn copy(&self) -> PathBuf {
            self.dir.path().join("l/results").join(SID).join("mac")
        }
        fn put(&self, rel: &str, text: &str) {
            let at = FsPath::new(&self.base).join(rel);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        /// Commits everything in the host's repository of the study.
        fn commit(&self) {
            let repo = FsPath::new(&self.base).join("results").join(SID);
            for args in [&["init", "-q"][..], &["symbolic-ref", "HEAD", "refs/heads/main"], &["add", "-A", "-f"], &["commit", "-q", "-m", "x"]] {
                let ok = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&repo)
                    .args(["-c", "user.name=ellrin", "-c", "user.email=ellrin@localhost", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
                    .args(args)
                    .status()
                    .unwrap();
                assert!(ok.success(), "{args:?}");
            }
        }
        async fn get(&self, rid: &str, path: &str) -> Result<(String, Vec<u8>), (StatusCode, String)> {
            let res = file(State(self.s.clone()), Path((SID.into(), rid.into())), Query(FileQuery { path: path.into() })).await.map_err(|e| (e.status, e.message))?;
            let kind = res.headers()[header::CONTENT_TYPE].to_str().unwrap().to_string();
            assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            Ok((kind, axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap().to_vec()))
        }
        async fn list(&self, rid: &str) -> Vec<ResultFile> {
            files(State(self.s.clone()), Path((SID.into(), rid.into()))).await.ok().unwrap().0
        }
    }

    fn tmux() -> Option<&'static str> {
        ["/opt/homebrew/bin/tmux", "/usr/local/bin/tmux", "/usr/bin/tmux"].into_iter().find(|p| FsPath::new(p).exists())
    }

    impl Drop for T {
        fn drop(&mut self) {
            if let Some(tmux) = tmux() {
                let _ = std::process::Command::new(tmux).args(["-L", &self.socket, "kill-server"]).output();
            }
        }
    }

    #[tokio::test]
    async fn a_run_that_ended_while_the_app_was_closed_comes_back_with_its_files() {
        if tmux().is_none() {
            eprintln!("no tmux here: skipped");
            return;
        }
        let t = T::new("end", &[("run_a", "mac"), ("run_off", "off")]);
        let command = "cd \"$LORELAB_OUT\"; echo '{\"dice\": 0.5}' > metrics.json; echo '<script>x</script>' > page.html; echo png > fig.png; dd if=/dev/zero of=model.bin bs=1048576 count=6 2>/dev/null";
        let job = JobSpec { id: "lab_run_a".into(), cwd: t.dir.path().to_string_lossy().into(), command: command.into(), env: [("LORELAB_STUDY".to_string(), SID.to_string())].into() };
        t.s.hosts_backend.start_job(&mac(&t), &job).await.unwrap();
        for _ in 0..200 {
            if FsPath::new(&t.base).join("jobs/lab_run_a/exit").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // asked right as it ends: the probe waits for the collecting
        let (first, second) = tokio::join!(t.sync(), t.sync());
        let (first, second) = if first.runs.is_empty() { (second, first) } else { (first, second) };
        assert_eq!((first.runs.as_slice(), second.runs.len()), (&["run_a".to_string()][..], 0), "{first:?} {second:?}");
        assert!(!first.commit.is_empty() && first.commit == second.commit && !first.at.is_empty());
        assert!(first.problems.len() == 1 && first.problems[0].contains("連不上「關著的」"), "{:?}", first.problems);
        let run = t.run("run_a");
        assert_eq!((run.status, run.final_metrics.get("dice")), (RunStatus::Done, Some(&0.5)));
        assert_eq!(t.run("run_off").status, RunStatus::Running);

        let list = t.list("run_a").await;
        let paths: Vec<&str> = list.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["ended", "exit", "metrics.json", "out.log", "out/fig.png", "out/model.bin", "out/page.html", "run.sh"]);
        let model = &list[5];
        assert_eq!((model.here, model.bytes, model.there.ends_with("/jobs/lab_run_a/out/model.bin")), (false, 6291456, true));
        assert_eq!(t.get("run_a", "out/fig.png").await.unwrap(), ("image/png".to_string(), b"png\n".to_vec()));
        assert_eq!(t.get("run_a", "out/page.html").await.unwrap().0, "text/plain; charset=utf-8");
        let e = t.get("run_a", "out/model.bin").await.unwrap_err();
        assert!(e.0 == StatusCode::NOT_FOUND && e.1.contains(&model.there), "{e:?}");
        assert!(t.list("run_off").await.is_empty());
    }

    fn mac(t: &T) -> HostConfig {
        t.s.store.list_hosts().unwrap()[0].clone()
    }

    #[tokio::test]
    async fn nothing_leaves_the_runs_folder_and_no_link_is_made() {
        let t = T::new("safe", &[("run_a", "mac")]);
        std::fs::write(t.dir.path().join("secret"), "mine").unwrap();
        t.put(&format!("results/{SID}/runs/lab_run_a/drawing.svg"), "<svg/>");
        std::os::unix::fs::symlink(t.dir.path().join("secret"), FsPath::new(&t.base).join(format!("results/{SID}/runs/lab_run_a/link"))).unwrap();
        t.commit();
        assert_eq!(t.sync().await.runs, ["run_a"]);
        let link = t.copy().join("runs/lab_run_a/link");
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "a link from a host must arrive as a plain file");
        // a link put there some other way is still not followed
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(t.dir.path().join("secret"), &link).unwrap();
        for path in ["link", "../../../../secret", "/etc/hosts", "./drawing.svg", ""] {
            assert!(t.get("run_a", path).await.is_err(), "{path:?}");
        }
        assert_eq!(t.get("run_a", "drawing.svg").await.unwrap().0, "text/plain; charset=utf-8");
        assert!(t.list("run_a").await.iter().all(|f| f.path != "link"));
    }

    #[tokio::test]
    async fn no_repository_is_not_a_problem_but_a_failed_collection_is_said() {
        let t = T::new("none", &[("run_a", "mac"), ("run_b", "mac"), ("run_c", "gone")]);
        let got = t.sync().await;
        assert!(got.commit.is_empty() && got.runs.is_empty());
        assert!(got.problems.len() == 1 && got.problems[0].contains("找不到主機「gone」"), "{:?}", got.problems);
        assert!(!t.copy().exists());

        for (job, file, text) in [("lab_run_a", "results.err", "主機沒有 git，請先安裝\n"), ("lab_run_b", "pid", "999999999\n")] {
            t.put(&format!("jobs/{job}/results.study"), SID);
            t.put(&format!("jobs/{job}/exit"), "0\n");
            t.put(&format!("jobs/{job}/{file}"), text);
        }
        let problems = t.sync().await.problems.join("\n");
        assert!(problems.contains("seed") && problems.contains("主機沒有 git") && problems.contains("lab_run_a"), "{problems}");
        assert!(problems.contains("被打斷") && problems.contains("lab_run_b"), "{problems}");
    }

    /// A stand-in for `ssh`: notes its arguments and runs the command in a folder that plays the host's home.
    #[tokio::test]
    async fn a_remote_host_is_fetched_over_ssh_with_its_options() {
        use std::os::unix::fs::PermissionsExt;
        let t = T::new("ssh", &[]);
        t.put(&format!("results/{SID}/runs/lab_run_a/exit"), "0\n");
        t.commit();
        let ssh = t.dir.path().join("ssh");
        let home = t.dir.path().join("home/.lorelab/results");
        std::fs::create_dir_all(&home).unwrap();
        std::os::unix::fs::symlink(FsPath::new(&t.base).join("results").join(SID), home.join(SID)).unwrap();
        std::fs::write(&ssh, format!("#!/bin/sh\necho \"$@\" > \"$0.log\"\nfor a; do last=$a; done\ncd {} && exec sh -c \"$last\"\n", shell_quote(&t.dir.path().join("home").to_string_lossy()))).unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut host = lb_core::fake::sample_hosts()[1].clone();
        (host.address, host.user, host.port, host.jump_host, host.ssh_key_path) = ("gpu.invalid".into(), "ellrin".into(), 2222, String::new(), String::new());
        let (command, url) = SystemHostBackend::default().git_source(&host, &format!("{HOST_BASE}/results/{SID}"));
        let command = command.unwrap().replacen("ssh", &shell_quote(&ssh.to_string_lossy()), 1);
        let (commit, new) = mirror(&t.dir.path().join("copy"), Some(&command), &url).await.unwrap();
        assert!(!commit.is_empty() && new.into_iter().eq(["lab_run_a".to_string()]));
        let said = std::fs::read_to_string(t.dir.path().join("ssh.log")).unwrap();
        assert!(said.contains("BatchMode=yes") && said.contains("ProxyCommand=false") && said.contains("ellrin@gpu.invalid git-upload-pack '.lorelab/results/study_t'"), "{said}");
    }

    #[tokio::test]
    async fn the_mock_server_asks_no_host() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let s = crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap();
        let got = sync(State(s), Path("study_seg_bench".into())).await.ok().unwrap().0;
        assert!(got.problems[0].contains("示範模式") && !d.join("l/results").exists());
    }
}
