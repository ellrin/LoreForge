//! Running an experiment for real, and the experiments of a piece of research.
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/{pid}/study` | `{}` → `StudyBundle` |
//! | `POST /api/studies/{sid}/experiments/{eid}/start` | `{ host_id, command, cwd?, seed?, config? }` → `RunRecord` |
//! | `POST /api/studies/{sid}/runs/{rid}/refresh` | → `RunRecord` |
//! | `POST /api/studies/{sid}/runs/{rid}/stop` | → `RunRecord` |
//! | `GET /api/studies/{sid}/runs/{rid}/log?lines=200` | → `{ text, state, exit_code }` |
//! | `GET /api/runs/live` | → `{ runs: [{ study, experiment, run }] }`, each refreshed |
//!
//! `study`: a new study named after the research (summary = its question, `chron_project_id` = `pid`), linked
//! (`app: "lb"`, `key` = the study id, stage `experiment`, `url` = `lore-lb://study/<id>`). Called again: the
//! linked study, not a second one.
//!
//! `start`: [`lb_core::HostBackend::start_job`]; only when it says the job started is a run written
//! (`running`, `tmux_session` = the job id, `started_at`, `git_sha` and `git_dirty` of `cwd` when it is a
//! repository). It failed → 502 with the host's words and no run. `command` empty → 400.
//!
//! `refresh`: [`lb_core::HostBackend::job_status`] → `status`, `ended_at`, `log_excerpt` (last 40 lines),
//! `final_metrics` (the job's `metrics.json`), `anomaly` (「中斷：…」, 「結束碼 1」). The host cannot be reached →
//! the run stays `running` and `anomaly` says so: not knowing is not a failure. A run that ended is not
//! asked again. When a run ends and the study has a `chron_project_id` that is a research:
//! `Research::report(Stage::Experiment)`, `items` = the study's experiments (done = has a finished run),
//! `text` = 「E2 跑完了：Dice 0.912」 or 「E2 中斷了」.
//!
//! No route ever answers that something ran, was sent or was saved when it was not.

use std::collections::BTreeMap;
use std::path::Path as FsPath;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Local, Utc};
use lb_core::StoreError;
use lb_core::jobs::{JobSpec, JobState, JobStatus};
use lb_core::types::*;
use lore_chron::research::{Link, Report, Research, Stage};
use lore_chron::research_http::At;
use lore_chron::types::CheckItem;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ApiError, Res, Shared, find_host, new_study_id};

/// Runs with a job of ours have a session named like this; others are records typed in by hand.
const JOB_PREFIX: &str = "lab_";
/// Held from loading a study to saving it: several runs are refreshed at once.
pub(crate) static WRITE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/research/{pid}/study", post(study))
        .route("/api/studies/{sid}/experiments/{eid}/start", post(start))
        .route("/api/studies/{sid}/runs/{rid}/refresh", post(refresh))
        .route("/api/studies/{sid}/runs/{rid}/stop", post(stop))
        .route("/api/studies/{sid}/runs/{rid}/log", get(log))
        .route("/api/runs/live", get(live))
}

fn open(at: &At) -> Result<Research, ApiError> {
    at.open().map_err(|f| ApiError { status: f.0, message: f.1 })
}

fn gateway(message: String) -> ApiError {
    ApiError { status: StatusCode::BAD_GATEWAY, message }
}

// ───────────────────────────── the study of a research ─────────────────────────────

async fn study(State(s): State<Shared>, Extension(at): Extension<At>, Path(pid): Path<String>) -> Res<StudyBundle> {
    let r = open(&at)?;
    let view = r.view(&pid).map_err(|e| {
        let f = lore_chron::research_http::Fail::from(e);
        ApiError { status: f.0, message: f.1 }
    })?;
    let _lock = WRITE.lock().await;
    let mut bundle = None;
    for link in view.stages.iter().flat_map(|x| &x.links).filter(|l| l.app == crate::APP_ID) {
        match s.store.load_study(&link.key) {
            Ok(b) => {
                bundle = Some(b);
                break;
            }
            // deleted since: make another
            Err(StoreError::NotFound(_)) => {}
            Err(e) => return Err(e.into()),
        }
    }
    if bundle.is_none() {
        if let Some(st) = s.store.list_studies()?.into_iter().find(|st| st.chron_project_id.as_deref() == Some(pid.as_str())) {
            bundle = Some(s.store.load_study(&st.id)?);
        }
    }
    let bundle = match bundle {
        Some(b) => b,
        None => {
            let now = Utc::now().to_rfc3339();
            let b = StudyBundle {
                study: Study {
                    id: new_study_id(&s),
                    name: view.name.clone(),
                    summary: view.question.clone(),
                    created_at: now.clone(),
                    updated_at: now,
                    chron_project_id: Some(pid.clone()),
                    paper_name: None,
                    repo_url: None,
                    repo_branch: None,
                    default_host_id: None,
                    work_dir: None,
                    dataset_bindings: BTreeMap::new(),
                    chron_auto_sync: true,
                },
                plans: vec![],
                experiments: vec![],
                timeline: vec![],
                thoughts: vec![],
                tables: vec![],
                blocks: lb_core::types::default_blocks(),
            };
            s.store.save_study(&b)?;
            b
        }
    };
    let id = bundle.study.id.clone();
    let link = Link {
        app: crate::APP_ID.into(),
        key: id.clone(),
        title: bundle.study.name.clone(),
        stage: Stage::Experiment,
        url: format!("lore-lb://study/{id}"),
        added: Local::now().date_naive(),
    };
    r.link(&pid, link).map_err(|e| ApiError::internal(format!("研究建好了，但沒有連上：{e}。再按一次")))?;
    Ok(Json(bundle))
}

// ───────────────────────────── start ─────────────────────────────

#[derive(Deserialize)]
struct StartReq {
    host_id: String,
    #[serde(default)]
    command: String,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    config: BTreeMap<String, Value>,
}

async fn start(State(s): State<Shared>, Path((sid, eid)): Path<(String, String)>, Json(req): Json<StartReq>) -> Res<RunRecord> {
    if req.command.trim().is_empty() {
        return Err(ApiError::bad("請輸入要執行的指令"));
    }
    let bundle = s.store.load_study(&sid)?;
    if !bundle.experiments.iter().any(|e| e.id == eid) {
        return Err(ApiError::not_found(format!("找不到實驗 {eid}")));
    }
    let host = find_host(&s, &req.host_id)?;
    let st = &bundle.study;
    let cwd = match req.cwd.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => c.to_string(),
        None if st.default_host_id.as_deref() == Some(host.id.as_str()) => st.work_dir.clone().unwrap_or_default(),
        None => String::new(),
    };
    let mut env = BTreeMap::new();
    let mut fingerprints = BTreeMap::new();
    for (alias, ds, loc) in s.store.resolve_study_paths(st, &host.id)? {
        if let Some(loc) = loc.filter(|_| !ds.default_env_var.is_empty()) {
            env.insert(ds.default_env_var, loc.path);
            fingerprints.insert(alias, loc.fingerprint);
        }
    }
    env.insert("LORELAB_SEED".into(), req.seed.to_string());
    // without the study the host does not know where to keep the results, and nothing comes back
    env.insert("LORELAB_STUDY".into(), sid.clone());

    let git = match cwd.is_empty() {
        true => None,
        false => s.hosts_backend.git_status(&host, &cwd).await.ok().filter(|g| g.is_repo),
    };
    // its own task: a page closed meanwhile must not leave a running job without a record
    let task = tokio::spawn(async move {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let run_id = format!("run_{}_{}", Utc::now().timestamp_millis(), SEQ.fetch_add(1, Ordering::Relaxed));
    let job = JobSpec { id: format!("{JOB_PREFIX}{run_id}"), cwd: cwd.clone(), command: req.command.clone(), env };
    // a host that does not answer before the launch has surely started nothing
    if let Err(e) = s.hosts_backend.job_status(&host, &job.id, 1).await {
        if no_answer(&e) {
            return Err(gateway(format!("沒有啟動：{e}")));
        }
    }
    let mut anomaly = None;
    if let Err(e) = s.hosts_backend.start_job(&host, &job).await {
        // the answer can be lost after the job started
        match s.hosts_backend.job_status(&host, &job.id, 1).await {
            Ok(_) => {}
            Err(x) if no_answer(&x) => anomaly = Some(UNCONFIRMED.to_string()),
            Err(_) => return Err(gateway(format!("沒有啟動：{e}"))),
        }
    }
    let run = RunRecord {
        id: run_id,
        exp_id: eid.clone(),
        seed: req.seed,
        host_id: host.id.clone(),
        gpu_ids: String::new(),
        command: req.command,
        cwd,
        git_sha: git.as_ref().map(|g| g.head_sha.clone()).filter(|h| h != "none").unwrap_or_default(),
        git_dirty: git.is_some_and(|g| g.dirty),
        config: req.config,
        dataset_fingerprints: fingerprints,
        tmux_session: Some(job.id.clone()),
        started_at: Utc::now().to_rfc3339(),
        ended_at: None,
        status: RunStatus::Running,
        metrics_history: vec![],
        final_metrics: BTreeMap::new(),
        checkpoint_path: None,
        log_excerpt: String::new(),
        anomaly,
    };
    let _lock = WRITE.lock().await;
    let saved = s.store.load_study(&sid).and_then(|mut b| {
        let exp = b.experiments.iter_mut().find(|e| e.id == eid).ok_or_else(|| StoreError::NotFound(format!("實驗 {eid}")))?;
        exp.runs.push(run.clone());
        exp.status = RunStatus::Running;
        b.study.updated_at = Utc::now().to_rfc3339();
        s.store.save_study(&b)
    });
    if let Err(e) = saved {
        // a job nobody has a record of would run unseen
        let left = match s.hosts_backend.stop_job(&host, &job.id).await {
            Ok(()) => "已把它停掉".to_string(),
            Err(x) => format!("而且停不掉（{x}），請到主機用 tmux attach -t {} 處理", job.id),
        };
        return Err(ApiError::internal(format!("啟動了但紀錄存不進去（{e}），{left}")));
    }
    Ok(Json(run))
    });
    task.await.map_err(|e| ApiError::internal(format!("啟動到一半出錯：{e}。請重新整理看有沒有這次執行")))?
}

// ───────────────────────────── refresh, stop, log, live ─────────────────────────────

fn load_run(s: &Shared, sid: &str, rid: &str) -> Result<RunRecord, ApiError> {
    s.store
        .load_study(sid)?
        .experiments
        .into_iter()
        .flat_map(|e| e.runs)
        .find(|r| r.id == rid)
        .ok_or_else(|| ApiError::not_found(format!("找不到這次執行 {rid}")))
}

/// The job behind a run that is still running; `None` = ended, or typed in by hand.
fn live_job(run: &RunRecord) -> Option<&str> {
    run.tmux_session.as_deref().filter(|j| run.status == RunStatus::Running && j.starts_with(JOB_PREFIX))
}

fn last_lines(text: &str, n: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(n)..].join("\n")
}

/// The launch's answer was lost and the host could not be asked: the next look decides.
const UNCONFIRMED: &str = "連線中斷，稍後會再確認";

/// The host was not reached, so its error says nothing about the job.
fn no_answer(e: &str) -> bool {
    e.starts_with("連不上")
}

fn apply(run: &mut RunRecord, seen: Result<JobStatus, String>) {
    let unconfirmed = run.anomaly.as_deref() == Some(UNCONFIRMED);
    let job = match seen {
        Err(e) if unconfirmed => {
            // the host answers and has no such job
            if !no_answer(&e) {
                (run.status, run.anomaly) = (RunStatus::Failed, Some("沒有啟動".into()));
                run.ended_at = Some(Utc::now().to_rfc3339());
            }
            return;
        }
        // not knowing is not a failure
        Err(e) => {
            run.anomaly = Some(format!("還不知道跑得如何：{e}"));
            return;
        }
        Ok(j) => j,
    };
    (run.status, run.anomaly) = match job.state {
        JobState::Running => (RunStatus::Running, None),
        JobState::Done => (RunStatus::Done, None),
        JobState::Failed => (RunStatus::Failed, Some(format!("結束碼 {}", job.exit_code.unwrap_or(-1)))),
        JobState::Interrupted => (RunStatus::Interrupted, Some("中斷：主機重開或程序被關掉，請重跑".into())),
    };
    run.log_excerpt = last_lines(&job.log, 40);
    run.final_metrics = job.metrics;
    run.ended_at = job.ended_at;
    if let Some(t) = job.started_at {
        run.started_at = t;
    }
}

/// Change a run that is still running, save it, and tell the research when it ended.
async fn settle(s: &Shared, at: &At, sid: &str, rid: &str, change: impl FnOnce(&mut RunRecord)) -> Result<RunRecord, ApiError> {
    let _lock = WRITE.lock().await;
    let mut b = s.store.load_study(sid)?;
    let (i, k) = b
        .experiments
        .iter()
        .enumerate()
        .find_map(|(i, e)| Some((i, e.runs.iter().position(|r| r.id == rid)?)))
        .ok_or_else(|| ApiError::not_found(format!("找不到這次執行 {rid}")))?;
    let run = &mut b.experiments[i].runs[k];
    if run.status != RunStatus::Running {
        return Ok(run.clone());
    }
    change(run);
    let ended = run.status != RunStatus::Running;
    let exp = &mut b.experiments[i];
    let has = |s: RunStatus| exp.runs.iter().any(|r| r.status == s);
    exp.status = if has(RunStatus::Running) {
        RunStatus::Running
    } else if has(RunStatus::Done) {
        RunStatus::Done
    } else {
        exp.runs.last().map_or(RunStatus::Planned, |r| r.status)
    };
    b.study.updated_at = Utc::now().to_rfc3339();
    s.store.save_study(&b)?;
    if ended {
        if let Err(e) = report(s, at, &b, i, k) {
            let run = &mut b.experiments[i].runs[k];
            let note = format!("沒有寫進 L-Chron：{e}");
            run.anomaly = Some(run.anomaly.take().map_or(note.clone(), |a| format!("{a}；{note}")));
            s.store.save_study(&b)?;
        }
    }
    Ok(b.experiments[i].runs[k].clone())
}

/// Report a finished run to L-Chron: updates the experiment stage when the bound project is a
/// `kind:research` project, and falls back to `chron_bridge::sync_study_to_chron` for any general
/// L-Chron project when `chron_auto_sync` is enabled.
fn report(s: &Shared, at: &At, b: &StudyBundle, i: usize, k: usize) -> Result<(), String> {
    let Some(pid) = b.study.chron_project_id.as_deref() else {
        return Ok(());
    };
    let r = at.open().map_err(|f| f.1)?;
    let exp = &b.experiments[i];
    let run = &exp.runs[k];
    let id = &exp.id;
    let text = match run.status {
        RunStatus::Done => {
            let key = &exp.primary_metric;
            match run.final_metrics.get_key_value(key).or_else(|| run.final_metrics.iter().next()) {
                // the job's spelling of the key may differ in case only
                Some((found, v)) => format!("{id} 跑完了：{} {v}", if found.eq_ignore_ascii_case(key) { key } else { found }),
                None => format!("{id} 跑完了"),
            }
        }
        RunStatus::Failed => format!("{id} 失敗了（{}）", run.anomaly.as_deref().unwrap_or("沒有結束碼")),
        RunStatus::Stopped => format!("{id} 停掉了"),
        _ => format!("{id} 中斷了"),
    };
    let items = b
        .experiments
        .iter()
        .map(|e| CheckItem { text: format!("{} {}", e.id, e.title), done: e.runs.iter().any(|r| r.status == RunStatus::Done) })
        .collect();
    let report = Report { app: crate::APP_ID.into(), text: text.clone(), refs: vec![format!("lore-lb://study/{}", b.study.id)], items: Some(items), pct: None };
    match r.report(pid, Stage::Experiment, &report, Local::now().date_naive()) {
        Ok(_) => Ok(()),
        // Not a kind:research project: sync experiment completion & primary metric to general L-Chron project.
        Err(lore_chron::Error::NotFound(_)) => {
            if b.study.chron_auto_sync {
                if let Some(chron_dir) = s.chron_dir.as_deref() {
                    let note = format!("【L-Lab】{} · {text}", b.study.name);
                    let _ = lb_core::chron_bridge::sync_study_to_chron(chron_dir, pid, b, Some(&note))?;
                }
            }
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

async fn refresh_run(s: &Shared, at: &At, sid: &str, rid: &str) -> Result<RunRecord, ApiError> {
    let run = load_run(s, sid, rid)?;
    let Some(job) = live_job(&run) else {
        return Ok(run);
    };
    let seen = match find_host(s, &run.host_id) {
        Ok(host) => s.hosts_backend.job_status(&host, job, 40).await,
        Err(e) => Err(e.message),
    };
    settle(s, at, sid, rid, |r| apply(r, seen)).await
}

async fn refresh(State(s): State<Shared>, Extension(at): Extension<At>, Path((sid, rid)): Path<(String, String)>) -> Res<RunRecord> {
    Ok(Json(refresh_run(&s, &at, &sid, &rid).await?))
}

async fn stop(State(s): State<Shared>, Extension(at): Extension<At>, Path((sid, rid)): Path<(String, String)>) -> Res<RunRecord> {
    let run = load_run(&s, &sid, &rid)?;
    if run.status != RunStatus::Running {
        return Ok(Json(run));
    }
    let Some(job) = live_job(&run) else {
        return Err(ApiError::bad("這筆紀錄不是 L-Lab 啟動的，請到執行它的地方停止"));
    };
    let host = find_host(&s, &run.host_id)?;
    // it may have ended by itself meanwhile: then that is what happened
    if let Ok(now) = s.hosts_backend.job_status(&host, job, 40).await {
        if now.state != JobState::Running {
            return Ok(Json(settle(&s, &at, &sid, &rid, |r| apply(r, Ok(now))).await?));
        }
    }
    s.hosts_backend.stop_job(&host, job).await.map_err(|e| gateway(format!("沒有停下來：{e}")))?;
    let after = s.hosts_backend.job_status(&host, job, 40).await;
    if after.as_ref().is_ok_and(|j| j.state == JobState::Running) {
        return Err(gateway("沒有停下來，請再按一次".into()));
    }
    let run = settle(&s, &at, &sid, &rid, |r| {
        if let Ok(j) = after {
            apply(r, Ok(j));
        }
        (r.status, r.anomaly) = (RunStatus::Stopped, None);
        r.ended_at.get_or_insert_with(|| Utc::now().to_rfc3339());
    })
    .await?;
    Ok(Json(run))
}

#[derive(Deserialize)]
struct LogQuery {
    lines: Option<usize>,
}

async fn log(State(s): State<Shared>, Path((sid, rid)): Path<(String, String)>, Query(q): Query<LogQuery>) -> Res<Value> {
    let run = load_run(&s, &sid, &rid)?;
    let lines = q.lines.unwrap_or(200).min(2000);
    let seen = match (&run.tmux_session, find_host(&s, &run.host_id)) {
        (Some(job), Ok(host)) if job.starts_with(JOB_PREFIX) => Some(s.hosts_backend.job_status(&host, job, lines).await),
        (Some(job), Err(e)) if job.starts_with(JOB_PREFIX) => Some(Err(e.message)),
        _ => None,
    };
    Ok(Json(match seen {
        Some(Ok(j)) => {
            // the record says stopped; the host only knows the exit code
            let state = if run.status == RunStatus::Running { json!(j.state) } else { json!(run.status) };
            json!({ "text": j.log, "state": state, "exit_code": j.exit_code })
        }
        other => json!({
            "text": last_lines(&run.log_excerpt, lines),
            "state": run.status,
            "exit_code": null,
            "error": other.and_then(Result::err).map(|e| format!("讀不到主機上的紀錄，這是上次看到的：{e}")),
        }),
    }))
}

/// Every running run, asked again (all at once: one host that is off does not hold the others).
pub(crate) async fn refresh_all(s: &Shared, at: &At) -> Result<Vec<Value>, ApiError> {
    let mut set = tokio::task::JoinSet::new();
    for st in s.store.list_studies()? {
        // one unreadable study must not hide the others
        let Ok(b) = s.store.load_study(&st.id) else {
            continue;
        };
        for run in b.experiments.iter().flat_map(|e| &e.runs).filter(|r| r.status == RunStatus::Running) {
            let (s, at, sid, run) = (s.clone(), at.clone(), st.id.clone(), run.clone());
            set.spawn(async move {
                let now = refresh_run(&s, &at, &sid, &run.id).await.unwrap_or_else(|e| {
                    let mut run = run.clone();
                    run.anomaly = Some(format!("沒有更新到：{}", e.message));
                    run
                });
                json!({ "study": sid, "experiment": now.exp_id.clone(), "run": now })
            });
        }
    }
    Ok(set.join_all().await)
}

async fn live(State(s): State<Shared>, Extension(at): Extension<At>) -> Res<Value> {
    Ok(Json(json!({ "runs": refresh_all(&s, &at).await? })))
}

/// The research folder of this app, for code outside these routes.
pub(crate) fn at(dir: Option<&FsPath>) -> At {
    dir.map_or_else(At::none, At::dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn app() -> (tempfile::TempDir, Shared, Arc<lb_core::fake::FakeHostBackend>) {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let shared = crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap();
        let hosts = Arc::new(lb_core::fake::FakeHostBackend::default());
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
        st.hosts_backend = hosts.clone();
        (dir, Arc::new(st), hosts)
    }

    async fn started(s: &Shared) -> RunRecord {
        let req = StartReq { host_id: "gpu-01".into(), command: "x".into(), cwd: None, seed: 1, config: BTreeMap::new() };
        start(State(s.clone()), Path(("study_seg_bench".into(), "E3".into())), Json(req)).await.ok().unwrap().0
    }

    #[tokio::test]
    async fn a_hand_written_run_is_left_alone_and_cannot_be_stopped() {
        let (_d, s, _) = app();
        let mut b = s.store.load_study("study_seg_bench").unwrap();
        let mut run = b.experiments[0].runs[0].clone();
        (run.id, run.status, run.tmux_session) = ("by_hand".into(), RunStatus::Running, Some("mine".into()));
        b.experiments[0].runs.push(run.clone());
        s.store.save_study(&b).unwrap();
        let at = At::none();
        assert_eq!(refresh_run(&s, &at, "study_seg_bench", "by_hand").await.ok().unwrap(), run);
        let stopped = stop(State(s.clone()), Extension(at), Path(("study_seg_bench".into(), "by_hand".into()))).await;
        assert_eq!(stopped.err().unwrap().status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_stop_that_cannot_reach_the_host_changes_nothing_and_a_lost_log_says_so() {
        let (_d, s, hosts) = app();
        let run = started(&s).await;
        *hosts.unreachable.lock().unwrap() = Some("連不上".into());
        let at = At::none();
        let e = stop(State(s.clone()), Extension(at), Path(("study_seg_bench".into(), run.id.clone()))).await.err().unwrap();
        assert_eq!(e.status, StatusCode::BAD_GATEWAY);
        assert_eq!(load_run(&s, "study_seg_bench", &run.id).ok().unwrap().status, RunStatus::Running);
        let l = log(State(s.clone()), Path(("study_seg_bench".into(), run.id)), Query(LogQuery { lines: None })).await.ok().unwrap().0;
        assert!(l["error"].as_str().unwrap().contains("連不上"), "{l}");
    }

    #[tokio::test]
    async fn a_page_closed_after_the_launch_still_leaves_a_record() {
        let (_d, s, hosts) = app();
        let lock = WRITE.lock().await;
        {
            let req = StartReq { host_id: "gpu-01".into(), command: "x".into(), cwd: None, seed: 1, config: BTreeMap::new() };
            let request = start(State(s.clone()), Path(("study_seg_bench".into(), "E3".into())), Json(req));
            tokio::pin!(request);
            while hosts.jobs.lock().unwrap().is_empty() {
                assert!(tokio::time::timeout(std::time::Duration::from_millis(5), &mut request).await.is_err());
            }
        }
        drop(lock);
        let recorded = || s.store.load_study("study_seg_bench").unwrap().experiments.iter().flat_map(|e| &e.runs).any(|r| r.status == RunStatus::Running);
        for _ in 0..200 {
            if recorded() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(recorded());
    }

    #[tokio::test]
    async fn a_launch_nobody_can_confirm_is_kept_until_the_host_says() {
        for started_there in [true, false] {
            let (_d, s, hosts) = app();
            *hosts.cut_at_start.lock().unwrap() = true;
            let run = started(&s).await;
            assert_eq!((run.status, run.anomaly.as_deref()), (RunStatus::Running, Some(UNCONFIRMED)));
            // still cut off: nothing is decided
            let at = At::none();
            assert_eq!(refresh_run(&s, &at, "study_seg_bench", &run.id).await.ok().unwrap().anomaly.as_deref(), Some(UNCONFIRMED));
            *hosts.unreachable.lock().unwrap() = None;
            if !started_there {
                hosts.jobs.lock().unwrap().clear();
            }
            let got = refresh_run(&s, &at, "study_seg_bench", &run.id).await.ok().unwrap();
            let want = if started_there { (RunStatus::Running, None) } else { (RunStatus::Failed, Some("沒有啟動")) };
            assert_eq!((got.status, got.anomaly.as_deref()), want);
        }
    }

    #[tokio::test]
    async fn a_run_that_ended_before_the_stop_is_not_called_stopped() {
        let (_d, s, hosts) = app();
        let run = started(&s).await;
        hosts.jobs.lock().unwrap().values_mut().for_each(|(_, j)| (j.state, j.exit_code) = (JobState::Done, Some(0)));
        let got = stop(State(s.clone()), Extension(At::none()), Path(("study_seg_bench".into(), run.id))).await.ok().unwrap().0;
        assert_eq!(got.status, RunStatus::Done);
    }

    #[tokio::test]
    async fn finished_run_auto_syncs_to_general_non_research_chron_project() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let chron_dir = d.join("chron");
        let chron = lore_chron::store::Store::open(&chron_dir).unwrap();
        let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
        chron
            .put_project(&lore_chron::types::Project {
                id: pid.clone(),
                name: "一般專案進度".into(),
                description: String::new(),
                tags: vec![],
                created: Local::now().date_naive(),
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();

        let shared = crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), Some(chron_dir.clone())).unwrap();
        let hosts = Arc::new(lb_core::fake::FakeHostBackend::default());
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
        st.hosts_backend = hosts.clone();
        let s = Arc::new(st);

        // Bind study to this general (non-research) L-Chron project.
        let mut b = s.store.load_study("study_seg_bench").unwrap();
        b.study.chron_project_id = Some(pid.clone());
        b.study.chron_auto_sync = true;
        s.store.save_study(&b).unwrap();

        let run = started(&s).await;
        hosts.jobs.lock().unwrap().values_mut().for_each(|(_, j)| {
            j.state = JobState::Done;
            j.exit_code = Some(0);
            j.metrics.insert("Dice".into(), 0.915);
        });
        let at = At::dir(&chron_dir);
        let got = refresh_run(&s, &at, "study_seg_bench", &run.id).await.ok().unwrap();
        assert_eq!(got.status, RunStatus::Done);
        assert!(got.anomaly.is_none(), "{got:?}");

        let today = Local::now().date_naive();
        let entries = chron.entries(&pid, today, today).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].text.contains("E3 跑完了"));
    }
}
