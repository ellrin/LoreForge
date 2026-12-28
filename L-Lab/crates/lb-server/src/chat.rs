//! The talk with an agent on a host.
//!
//! | route | what |
//! |---|---|
//! | `GET /api/studies/{sid}/chat` | the [`Chat`]; a running turn is looked at first |
//! | `POST /api/studies/{sid}/chat` | [`ChatSend`] → the new [`ChatTurn`]; 409 while one runs |
//! | `POST /api/studies/{sid}/chat/{tid}/stop` | → the turn | (`?give_up=true`: do not wait for a host that is gone)
//! | `GET /api/hosts/{hid}/agents/{kind}/models` | `[AgentModel]`, what the account on that host can use |
//! | `GET /api/hosts/{hid}/agents/{kind}/usage` | [`AgentUsage`] |

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use lb_agent::chat as agent;
use lb_core::jobs::{JobSpec, JobState, JobStatus};
use lb_core::remote::{AgentModel, AgentUsage, Chat, ChatSend, ChatTurn, TurnState};
use lb_core::traits::HostBackend;
use lb_core::types::*;
use lb_ssh::{shell_quote, shell_quote_path};
use serde::{Deserialize, Serialize};

use crate::research::WRITE;
use crate::{ApiError, Res, Shared, find_host};

/// The log is read whole as far as the host hands it over (the last 200 KB).
const LOG_LINES: usize = 5000;
const LOST: &str = "連線中斷，稍後會再確認";
const NO_RECORD: &str = "沒有交紀錄";
const BAD_NOTE: &str = "紀錄區塊讀不懂，沒有寫進研究";
/// Longest a mark of 「in use」 lasts when nobody takes it away.
const IN_USE: Duration = Duration::from_secs(12 * 3600);

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/studies/{sid}/chat", get(chat_get).post(send))
        .route("/api/studies/{sid}/chat/{tid}/stop", post(stop))
        .route("/api/hosts/{hid}/agents/{kind}/models", get(models))
        .route("/api/hosts/{hid}/agents/{kind}/usage", get(usage))
}

// ───────────────────────────── the file ─────────────────────────────

/// What the last turn was told.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Seen {
    timeline: Vec<TimelineRecord>,
    blocks: Vec<Block>,
    results: String,
    progress: String,
}

/// `chats/<study>.json`: the [`Chat`], and what the server needs to end the running turn.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    #[serde(flatten)]
    chat: Chat,
    seen: Option<Seen>,
    /// The folder of the last turn: a CLI's conversation belongs to it.
    dir: String,
    /// The repository as the running turn found it.
    before: Option<GitStatusReport>,
    /// The empty block marked `asked` for the running turn.
    asked: String,
    stopping: bool,
    /// The conversation the running turn goes on with.
    resumed: String,
}

fn file(s: &Shared, sid: &str) -> PathBuf {
    s.store.local_dir.join("chats").join(format!("{sid}.json"))
}

fn load(s: &Shared, sid: &str) -> Result<Stored, ApiError> {
    lb_core::store::validate_id(sid)?;
    let at = file(s, sid);
    match std::fs::read(&at) {
        // never taken for empty: the next save would wipe the talk
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| ApiError::internal(format!("對話紀錄讀不懂，把 {} 改名後再開", at.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
        Err(e) => Err(ApiError::internal(format!("讀不到對話紀錄：{e}，檢查權限後再開"))),
    }
}

fn save(s: &Shared, sid: &str, stored: &Stored) -> Result<(), ApiError> {
    let raw = serde_json::to_vec_pretty(stored).map_err(|e| ApiError::internal(e.to_string()))?;
    lb_core::store::atomic_write(&file(s, sid), &raw).map_err(|e| ApiError::internal(format!("對話存不進去：{e}，檢查磁碟空間後再試")))
}

/// One lock per chat: a turn is ended once, and only one runs.
fn lock(s: &Shared, sid: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: LazyLock<Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(Default::default);
    LOCKS.lock().unwrap().entry(file(s, sid)).or_default().clone()
}

fn running(chat: &Chat) -> Option<usize> {
    chat.turns.iter().rposition(|t| t.state == TurnState::Running)
}

fn gateway(message: String) -> ApiError {
    ApiError { status: StatusCode::BAD_GATEWAY, message }
}

/// The host was not reached, so its error says nothing about the job.
fn no_answer(e: &str) -> bool {
    e.starts_with("連不上")
}

fn note_line(doing: &mut Vec<String>, line: &str) {
    if !doing.iter().any(|d| d == line) {
        doing.push(line.into());
    }
}

/// The log's start falls away as it grows: what was seen stays, what is new is added.
fn merge(doing: &mut Vec<String>, new: &[String]) {
    let overlap = (0..=doing.len().min(new.len())).rev().find(|&n| doing[doing.len() - n..] == new[..n]).unwrap_or(0);
    doing.extend_from_slice(&new[overlap..]);
}

// ───────────────────────────── looking at a turn ─────────────────────────────

async fn chat_get(State(s): State<Shared>, Path(sid): Path<String>) -> Res<Chat> {
    s.store.load_study(&sid)?;
    let lock = lock(&s, &sid);
    let _held = lock.lock().await;
    let mut stored = load(&s, &sid)?;
    look(&s, &sid, &mut stored).await?;
    Ok(Json(stored.chat))
}

/// Ask the host about the running turn, and end it when it has ended.
async fn look(s: &Shared, sid: &str, stored: &mut Stored) -> Result<(), ApiError> {
    let Some(i) = running(&stored.chat) else { return Ok(()) };
    let old = stored.chat.turns[i].clone();
    let host = match find_host(s, &old.host_id) {
        Ok(h) => h,
        Err(e) if e.status == StatusCode::NOT_FOUND => {
            close(s, sid, stored, i, "這台主機已經移除了，換一台再送一次".into()).await?;
            return save(s, sid, stored);
        }
        Err(e) => return Err(e),
    };
    match s.hosts_backend.job_status(&host, &old.id, LOG_LINES).await {
        Err(e) if no_answer(&e) => note_line(&mut stored.chat.turns[i].doing, LOST),
        Err(e) => close(s, sid, stored, i, format!("主機上找不到這次的工作（{e}），請再送一次")).await?,
        Ok(job) => {
            keep_in_use(s, &host, &old);
            let reply = agent::parse_log(old.kind, &job.log);
            let turn = &mut stored.chat.turns[i];
            turn.doing.retain(|d| d != LOST);
            merge(&mut turn.doing, &reply.doing);
            if !reply.cli_session.is_empty() {
                turn.cli_session = reply.cli_session.clone();
            }
            (turn.tokens_in, turn.tokens_out) = (reply.tokens_in, reply.tokens_out);
            if job.state == JobState::Running {
                let shown = agent::split_lore(&reply.text).0;
                if !shown.is_empty() {
                    turn.text = shown;
                }
            } else {
                finish(s, sid, stored, i, &host, job, reply).await?;
            }
        }
    }
    if stored.chat.turns[i] != old {
        save(s, sid, stored)?;
    }
    Ok(())
}

/// A turn that ends without a log to read.
async fn close(s: &Shared, sid: &str, stored: &mut Stored, i: usize, why: String) -> Result<(), ApiError> {
    let stopped = stored.stopping;
    let turn = &mut stored.chat.turns[i];
    turn.doing.retain(|d| d != LOST);
    turn.state = if stopped { TurnState::Stopped } else { TurnState::Failed };
    turn.error = if stopped { String::new() } else { why };
    turn.ended_at = Utc::now().to_rfc3339();
    release(s, sid, stored).await
}

/// Forget what belonged to the running turn; a block it did not fill is no longer 「asked」.
async fn release(s: &Shared, sid: &str, stored: &mut Stored) -> Result<(), ApiError> {
    if !stored.asked.is_empty() {
        let _write = WRITE.lock().await;
        let mut b = s.store.load_study(sid)?;
        if let Some(block) = b.blocks.iter_mut().find(|x| x.id == stored.asked && x.state == "asked") {
            block.state = String::new();
            s.store.save_study(&b)?;
        }
    }
    (stored.asked, stored.before, stored.stopping, stored.resumed) = Default::default();
    Ok(())
}

fn changed(before: &GitStatusReport, after: &GitStatusReport) -> bool {
    let files = |g: &GitStatusReport| g.files.iter().filter(|f| !f.path.contains(".lorelab")).map(|f| (f.path.clone(), f.code.clone())).collect::<BTreeSet<_>>();
    before.head_sha != after.head_sha || files(before) != files(after)
}

async fn finish(s: &Shared, sid: &str, stored: &mut Stored, i: usize, host: &HostConfig, job: JobStatus, reply: agent::Reply) -> Result<(), ApiError> {
    let mut turn = stored.chat.turns[i].clone();
    let name = agent::short_name(turn.kind);
    let silent = reply.text.is_empty() && !reply.finished;
    turn.state = match job.state {
        JobState::Done if reply.error.is_empty() && !silent => TurnState::Done,
        state if stored.stopping && state != JobState::Done => TurnState::Stopped,
        _ => TurnState::Failed,
    };
    let last = if reply.last_words.is_empty() { String::new() } else { format!("：{}", reply.last_words) };
    turn.error = match turn.state {
        TurnState::Failed if !reply.error.is_empty() => reply.error.clone(),
        TurnState::Failed => match job.state {
            JobState::Interrupted => "主機重開或工作被關掉，沒有跑完；請再送一次".into(),
            JobState::Done => format!("沒有收到 {name} 的回覆{last}。看下方終端再送一次"),
            _ => format!("{name} 沒有跑完（結束碼 {}）{last}。看下方終端再送一次", job.exit_code.unwrap_or(-1)),
        },
        _ => String::new(),
    };
    turn.ended_at = job.ended_at.unwrap_or_else(|| Utc::now().to_rfc3339());
    if turn.state == TurnState::Done && turn.cli_session.is_empty() {
        turn.cli_session = stored.resumed.clone();
    }

    let (shown, body, earlier) = agent::split_lore(&reply.text);
    match body.map(|b| agent::parse_note(&b)) {
        Some(Some((note, mut problems))) => {
            let _write = WRITE.lock().await;
            let mut b = s.store.load_study(sid)?;
            let (written, refused) = agent::apply_note(&mut b, &note, &turn.id, turn.kind.cli_name(), &Utc::now().to_rfc3339());
            b.study.updated_at = Utc::now().to_rfc3339();
            s.store.save_study(&b)?;
            if !written.progress.is_empty() {
                stored.chat.progress = written.progress.clone();
            }
            problems.extend(refused);
            if earlier > 0 {
                problems.push("回覆裡有好幾個紀錄區塊，只收最後一個".into());
            }
            problems.iter().for_each(|p| note_line(&mut turn.doing, p));
            (turn.text, turn.note) = (shown, written);
        }
        Some(None) => {
            note_line(&mut turn.doing, BAD_NOTE);
            turn.text = reply.text.clone();
        }
        None => {
            if !shown.is_empty() {
                turn.text = shown;
            }
            if let Some(before) = &stored.before {
                match s.hosts_backend.git_status(host, &stored.dir).await {
                    Ok(after) if changed(before, &after) => note_line(&mut turn.doing, NO_RECORD),
                    Ok(_) => {}
                    Err(_) => note_line(&mut turn.doing, "讀不到 git 狀態，沒辦法確認主機上有沒有改檔案"),
                }
            }
        }
    }
    stored.chat.turns[i] = turn;
    release(s, sid, stored).await
}

// ───────────────────────────── in use ─────────────────────────────

/// Mark the CLI in use until the job ends, so the automatic update does not replace it under a running turn.
async fn hold(marks: PathBuf, hosts: Arc<dyn HostBackend>, host: HostConfig, job: String, cli: &'static str, every: Duration) {
    let _using = lore_llm::cli_updates::using_in(&marks, cli, IN_USE);
    let since = tokio::time::Instant::now();
    while since.elapsed() < IN_USE {
        tokio::time::sleep(every).await;
        match hosts.job_status(&host, &job, 1).await {
            Ok(j) if j.state == JobState::Running => {}
            Err(e) if no_answer(&e) => {}
            _ => break,
        }
    }
}

fn keep_in_use(s: &Shared, host: &HostConfig, turn: &ChatTurn) {
    static HELD: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Default::default);
    if host.kind != HostKind::LocalMac || s.isolated {
        return;
    }
    let Some(marks) = lore_home::ports::cache_dir() else { return };
    let id = turn.id.clone();
    if HELD.lock().unwrap().insert(id.clone()) {
        let held = hold(marks, s.hosts_backend.clone(), host.clone(), id.clone(), turn.kind.cli_name(), Duration::from_secs(5));
        tokio::spawn(async move {
            held.await;
            HELD.lock().unwrap().remove(&id);
        });
    }
}

// ───────────────────────────── send ─────────────────────────────

/// The study's folder on its own host, else the host's work folder, else home.
fn work_dir(study: &Study, host: &HostConfig) -> String {
    let own = study.work_dir.as_deref().filter(|_| study.default_host_id.as_deref() == Some(host.id.as_str()));
    [own.unwrap_or(""), &host.work_root].into_iter().map(str::trim).find(|d| !d.is_empty()).unwrap_or("~").to_string()
}

/// The whole timeline beside the work; its path, or `None` when it could not be written.
async fn write_timeline(hosts: &dyn HostBackend, host: &HostConfig, dir: &str, text: &str) -> Option<String> {
    let folder = format!("{}/.lorelab", dir.trim_end_matches('/'));
    let at = format!("{folder}/timeline.md");
    hosts.write_file(host, &at, text).await.ok()?;
    // the author's reasons must not ride into the project's repository
    let _ = hosts.write_file(host, &format!("{folder}/.gitignore"), "*\n").await;
    Some(at)
}

async fn send(State(s): State<Shared>, Path(sid): Path<String>, Json(req): Json<ChatSend>) -> Res<ChatTurn> {
    // its own task: a page closed meanwhile must not leave a running job without a record
    let task = tokio::spawn(start(s, sid, req));
    task.await.map_err(|e| ApiError::internal(format!("送出到一半出錯：{e}。重新整理看有沒有送出")))?.map(Json)
}

async fn start(s: Shared, sid: String, req: ChatSend) -> Result<ChatTurn, ApiError> {
    if req.prompt.trim().is_empty() {
        return Err(ApiError::bad("請輸入要說的話"));
    }
    s.store.load_study(&sid)?;
    let lock = lock(&s, &sid);
    let _held = lock.lock().await;
    let mut stored = load(&s, &sid)?;
    look(&s, &sid, &mut stored).await?;
    if running(&stored.chat).is_some() {
        return Err(ApiError { status: StatusCode::CONFLICT, message: "上一句還在跑，等它做完或按停止".into() });
    }
    let host = find_host(&s, &req.host_id)?;
    let bundle = s.store.load_study(&sid)?;
    if !req.block_id.is_empty() && !bundle.blocks.iter().any(|b| b.id == req.block_id) {
        return Err(ApiError::not_found("找不到這個區塊，重新整理後再試"));
    }
    let dir = work_dir(&bundle.study, &host);
    // writing into a mistyped folder would create it, and the agent would work in an empty one
    let offline = |e: String| gateway(format!("連不上「{}」，確認連線後再送一次：{}", host.name, e.lines().next().unwrap_or("")));
    match s.hosts_backend.exec_command(&host, None, &format!("test -d {}", shell_quote_path(&dir))).await {
        Ok((0, _, _)) => {}
        Ok((1, _, _)) => return Err(ApiError::bad(format!("主機上找不到資料夾 {dir}，在左側重新選專案資料夾"))),
        Ok((_, _, err)) => return Err(offline(err)),
        Err(e) => return Err(offline(e)),
    }

    static SEQ: AtomicU32 = AtomicU32::new(0);
    let tid = format!("chat_{}_{}", Utc::now().timestamp_millis(), SEQ.fetch_add(1, Ordering::Relaxed));
    let session = agent::session_to_resume(&stored.chat, req.kind, &host.id).filter(|_| stored.dir == dir).unwrap_or("").to_string();
    let prompt_file = format!("~/.lorelab/prompts/{tid}.md");
    let command = agent::command(&agent::Invocation {
        kind: req.kind,
        model: req.model.trim(),
        effort: req.effort.trim(),
        safety: req.safety,
        session: &session,
        prompt_file: &prompt_file,
    })
    .map_err(ApiError::bad)?;

    let timeline = write_timeline(s.hosts_backend.as_ref(), &host, &dir, &agent::timeline_markdown(&bundle)).await;
    let told = stored.seen.as_ref().map(|x| agent::Told { timeline: &x.timeline, blocks: &x.blocks, results: &x.results, progress: &x.progress });
    let prompt = agent::prompt_for(
        &bundle,
        &stored.chat,
        &agent::Ask { kind: req.kind, safety: req.safety, prompt: &req.prompt, block_id: &req.block_id, timeline_file: timeline.as_deref(), resume: !session.is_empty(), told },
    );
    // Linux takes at most 128 KB in one argument, which is how agy reads it
    if req.kind == AgentKind::Agy && prompt.len() > 128_000 {
        return Err(ApiError::bad("這次要說的太長，agy 收不下；分次送，或換 Claude Code、Codex"));
    }
    s.hosts_backend.write_file(&host, &prompt_file, &prompt).await.map_err(|e| gateway(format!("沒有送出，內容寫不到主機：{e}。確認連線和磁碟空間後再送一次")))?;

    let mut doing = Vec::new();
    if timeline.is_none() {
        doing.push("時間軸沒寫到主機上，這次只帶最近的幾筆".to_string());
    }
    let before = match s.hosts_backend.git_status(&host, &dir).await {
        Ok(g) => Some(g).filter(|g| g.is_repo),
        Err(_) => {
            doing.push("讀不到 git 狀態，這次不會檢查有沒有漏交紀錄".into());
            None
        }
    };
    let job = JobSpec { id: tid.clone(), cwd: dir.clone(), command, env: BTreeMap::new() };
    if let Err(e) = s.hosts_backend.start_job(&host, &job).await {
        // the answer can be lost after the job started
        match s.hosts_backend.job_status(&host, &tid, 1).await {
            Ok(_) => {}
            Err(x) if no_answer(&x) => doing.push(LOST.into()),
            Err(_) => {
                let _ = s.hosts_backend.exec_command(&host, None, &format!("rm -f {}", shell_quote_path(&prompt_file))).await;
                return Err(gateway(format!("沒有送出：{e}")));
            }
        }
    }

    let turn = ChatTurn {
        id: tid.clone(),
        host_id: host.id.clone(),
        kind: req.kind,
        model: req.model.trim().into(),
        effort: req.effort.trim().into(),
        safety: req.safety,
        prompt: req.prompt,
        state: TurnState::Running,
        text: String::new(),
        doing,
        error: String::new(),
        cli_session: String::new(),
        tokens_in: 0,
        tokens_out: 0,
        started_at: Utc::now().to_rfc3339(),
        ended_at: String::new(),
        note: Default::default(),
    };
    stored.seen = Some(Seen { timeline: bundle.timeline.clone(), blocks: bundle.blocks.clone(), results: agent::results(&bundle), progress: stored.chat.progress.clone() });
    (stored.dir, stored.before, stored.resumed, stored.stopping) = (dir, before, session, false);
    stored.chat.turns.push(turn.clone());
    let marked = async {
        if !req.block_id.is_empty() {
            let _write = WRITE.lock().await;
            let mut b = s.store.load_study(&sid)?;
            let empty = |x: &&mut Block| x.id == req.block_id && x.state.is_empty() && !agent::confirmed(x) && !DRAWN_BLOCKS.contains(&x.kind.as_str());
            if let Some(block) = b.blocks.iter_mut().find(empty) {
                block.state = "asked".into();
                stored.asked = block.id.clone();
                s.store.save_study(&b)?;
            }
        }
        save(&s, &sid, &stored)
    };
    if let Err(e) = marked.await {
        // a job nobody has a record of would run unseen
        let left = match s.hosts_backend.stop_job(&host, &tid).await {
            Ok(()) => "已把它停掉".to_string(),
            Err(x) => format!("而且停不掉（{x}），到主機用 tmux attach -t {tid} 處理"),
        };
        return Err(ApiError::internal(format!("送出了但紀錄存不進去（{}），{left}", e.message)));
    }
    keep_in_use(&s, &host, &turn);
    Ok(turn)
}

// ───────────────────────────── stop ─────────────────────────────

#[derive(Debug, Default, Deserialize)]
struct StopHow {
    /// Do not wait for a host that does not answer: without it one lost host locks the talk for good.
    #[serde(default)]
    give_up: bool,
}

async fn stop(State(s): State<Shared>, Path((sid, tid)): Path<(String, String)>, Query(how): Query<StopHow>) -> Res<ChatTurn> {
    s.store.load_study(&sid)?;
    let lock = lock(&s, &sid);
    let _held = lock.lock().await;
    let mut stored = load(&s, &sid)?;
    // it may have ended by itself meanwhile: then that is what happened
    look(&s, &sid, &mut stored).await?;
    let i = stored.chat.turns.iter().position(|t| t.id == tid).ok_or_else(|| ApiError::not_found("找不到這一句，重新整理後再試"))?;
    if stored.chat.turns[i].state == TurnState::Running {
        if how.give_up && stored.chat.turns[i].doing.iter().any(|d| d == LOST) {
            stored.stopping = true;
            close(&s, &sid, &mut stored, i, String::new()).await?;
            note_line(&mut stored.chat.turns[i].doing, "沒等主機回應，它可能還在主機上跑");
            save(&s, &sid, &stored)?;
            return Ok(Json(stored.chat.turns[i].clone()));
        }
        let host = find_host(&s, &stored.chat.turns[i].host_id)?;
        s.hosts_backend.stop_job(&host, &tid).await.map_err(|e| gateway(format!("沒有停下來：{e}。再按一次")))?;
        if s.hosts_backend.job_status(&host, &tid, 1).await.is_ok_and(|j| j.state == JobState::Running) {
            return Err(gateway("沒有停下來，請再按一次".into()));
        }
        // kept, so a look that cannot reach the host now still calls it stopped later
        stored.stopping = true;
        save(&s, &sid, &stored)?;
        look(&s, &sid, &mut stored).await?;
    }
    Ok(Json(stored.chat.turns[i].clone()))
}

// ───────────────────────────── models and usage ─────────────────────────────

const CODEX_MODELS: &str = r#"cat "${CODEX_HOME:-$HOME/.codex}/models_cache.json""#;
/// Only the rate_limits object leaves the host: a session file holds the conversations.
const CODEX_USAGE: &str = r#"d="${CODEX_HOME:-$HOME/.codex}/sessions"; [ -d "$d" ] || exit 0; find "$d" -type f -name '*.jsonl' -exec ls -t {} + 2>/dev/null | head -n 5 | while IFS= read -r f; do m=$(grep -oE '"rate_limits":\{([^{}]|\{[^{}]*\})*\}' "$f" | tail -n 1); if [ -n "$m" ]; then printf '%s\n' "$m"; break; fi; done"#;

/// What a command prints on the host; `Err` = the host or the command said no.
async fn ask_host(s: &Shared, host: &HostConfig, script: &str) -> Result<String, String> {
    match s.hosts_backend.exec_command(host, None, script).await {
        Ok((0, out, _)) => Ok(out),
        Ok((code, out, err)) => Err(format!("{err}{out}（exit {code}）")),
        Err(e) => Err(e),
    }
}

fn agy(what: &str) -> String {
    format!("{}; agy {}", agent::PATH, what.split(' ').map(shell_quote).collect::<Vec<_>>().join(" "))
}

async fn models(State(s): State<Shared>, Path((hid, kind)): Path<(String, AgentKind)>) -> Res<Vec<AgentModel>> {
    let host = find_host(&s, &hid)?;
    Ok(Json(match kind {
        AgentKind::Claude => agent::claude_models(),
        AgentKind::Agy => ask_host(&s, &host, &agy("models")).await.map(|o| agent::agy_models(&o)).unwrap_or_default(),
        AgentKind::Codex => ask_host(&s, &host, CODEX_MODELS).await.map(|o| agent::codex_models(&o)).unwrap_or_default(),
    }))
}

async fn usage(State(s): State<Shared>, Path((hid, kind)): Path<(String, AgentKind)>) -> Res<AgentUsage> {
    let host = find_host(&s, &hid)?;
    let asked = match kind {
        AgentKind::Claude => return Ok(Json(AgentUsage { note: "請在終端機輸入 claude，再打 /usage".into(), ..Default::default() })),
        AgentKind::Agy => ask_host(&s, &host, &agy("usage --json")).await.map(|o| agent::agy_usage(&o)),
        AgentKind::Codex => ask_host(&s, &host, CODEX_USAGE).await.map(|o| agent::codex_usage(&o)),
    };
    Ok(Json(asked.unwrap_or_else(|e| {
        let why: String = e.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(160).collect();
        AgentUsage { note: format!("讀不到用量，確認「{}」連得上、已安裝並登入後再看：{why}", host.name), ..Default::default() }
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lb_core::fake::FakeHostBackend;
    use serde_json::json;

    const SID: &str = "study_seg_bench";

    fn app() -> (tempfile::TempDir, Shared, Arc<FakeHostBackend>) {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let shared = crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap();
        let hosts = Arc::new(FakeHostBackend::default());
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
        st.hosts_backend = hosts.clone();
        let mut b = st.store.load_study(SID).unwrap();
        (b.blocks, b.timeline) = (default_blocks(), b.timeline.split_off(5));
        b.timeline.iter_mut().zip(1..).for_each(|(t, n)| (t.step, t.why) = (n, String::new()));
        st.store.save_study(&b).unwrap();
        (dir, Arc::new(st), hosts)
    }

    fn req(kind: AgentKind, prompt: &str) -> ChatSend {
        ChatSend { host_id: "gpu-01".into(), kind, model: String::new(), effort: String::new(), safety: Default::default(), prompt: prompt.into(), block_id: String::new() }
    }

    async fn say(s: &Shared, r: ChatSend) -> Result<ChatTurn, (u16, String)> {
        send(State(s.clone()), Path(SID.into()), Json(r)).await.map(|j| j.0).map_err(|e| (e.status.as_u16(), e.message))
    }

    async fn talk(s: &Shared) -> Chat {
        chat_get(State(s.clone()), Path(SID.into())).await.ok().unwrap().0
    }

    async fn halt(s: &Shared, tid: &str) -> Result<ChatTurn, String> {
        stop(State(s.clone()), Path((SID.into(), tid.into())), Query(StopHow::default())).await.map(|j| j.0).map_err(|e| e.message)
    }

    fn set_job(h: &FakeHostBackend, id: &str, state: JobState, log: &str) {
        let mut jobs = h.jobs.lock().unwrap();
        let (_, st) = jobs.get_mut(id).unwrap();
        (st.state, st.log) = (state, log.to_string());
        st.exit_code = match state {
            JobState::Done => Some(0),
            JobState::Failed => Some(1),
            _ => None,
        };
    }

    /// A claude log whose answer is `text`.
    fn answered(text: &str) -> String {
        format!("{}\n{}", json!({"type":"assistant","session_id":"s-9","message":{"content":[{"type":"text","text":text}]}}), json!({"type":"result","subtype":"success","session_id":"s-9","result":text,"usage":{"input_tokens":3,"output_tokens":4}}))
    }

    async fn prompt_of(s: &Shared, h: &FakeHostBackend, tid: &str) -> String {
        let host = find_host(s, "gpu-01").ok().unwrap();
        h.read_file(&host, &format!("~/.lorelab/prompts/{tid}.md")).await.unwrap()
    }

    #[tokio::test]
    async fn a_note_is_written_once_and_the_next_turn_goes_on() {
        let (_d, s, h) = app();
        let mut r = req(AgentKind::Claude, "把驗證集重切");
        r.block_id = "data".into();
        let first = say(&s, r).await.unwrap();
        assert_eq!(first.state, TurnState::Running);
        assert_eq!(s.store.load_study(SID).unwrap().blocks[0].state, "asked");
        assert_eq!(say(&s, req(AgentKind::Codex, "x")).await.unwrap_err().0, 409);
        let job = h.jobs.lock().unwrap()[&first.id].0.clone();
        assert_eq!(job.cwd, "/workspace/ellrin/seg-bench");
        assert!(job.command.contains("claude -p") && !job.command.contains("--resume") && !job.command.contains("重切"), "{}", job.command);
        let prompt = prompt_of(&s, &h, &first.id).await;
        assert!(prompt.contains("把驗證集重切") && prompt.contains("seg-bench/.lorelab/timeline.md") && prompt.contains("id `data`"));
        let host = find_host(&s, "gpu-01").ok().unwrap();
        assert!(h.read_file(&host, "/workspace/ellrin/seg-bench/.lorelab/timeline.md").await.unwrap().contains("作者沒有說"));

        set_job(&h, &first.id, JobState::Running, &json!({"type":"assistant","session_id":"s-9","message":{"content":[{"type":"text","text":"看一下\n```lore\n{\"st"}]}}).to_string());
        assert_eq!(talk(&s).await.turns[0].text, "看一下");

        let note = json!({"steps":[{"what":"重切驗證集","why":"舊切分有重複病人","by":"author","about":"data"}],"blocks":[{"id":"data","fields":[{"label":"切分","value":"8:2"}]}],"progress":"E3 待跑"});
        set_job(&h, &first.id, JobState::Done, &answered(&format!("做好了\n```lore\n{note}\n```")));
        let (a, b) = tokio::join!(talk(&s), talk(&s));
        assert_eq!(a, b);
        let t = &a.turns[0];
        assert_eq!((t.state, t.text.as_str(), a.progress.as_str(), t.tokens_out), (TurnState::Done, "做好了", "E3 待跑", 4));
        assert_eq!((t.note.steps[0].step, t.note.steps[0].by.as_str(), t.note.blocks[0].state.as_str()), (3, "claude", "draft"));
        assert!(!t.doing.iter().any(|d| d == NO_RECORD));
        let study = s.store.load_study(SID).unwrap();
        assert_eq!((study.timeline.len(), study.timeline[2].why.as_str(), study.blocks[0].state.as_str()), (3, "舊切分有重複病人", "draft"));

        // the chat file lost the ending (the app was killed between the two saves): still once
        let mut stored = load(&s, SID).ok().unwrap();
        stored.chat.turns[0].state = TurnState::Running;
        save(&s, SID, &stored).ok().unwrap();
        assert_eq!(talk(&s).await.turns[0].note.steps.len(), 1);
        assert_eq!(s.store.load_study(SID).unwrap().timeline.len(), 3);

        let second = say(&s, req(AgentKind::Claude, "再來")).await.unwrap();
        assert!(h.jobs.lock().unwrap()[&second.id].0.command.contains("--resume 's-9'"));
        let prompt = prompt_of(&s, &h, &second.id).await;
        assert!(prompt.contains("Changed since") && prompt.contains("重切驗證集") && !prompt.contains("把驗證集重切"), "{prompt}");
        set_job(&h, &second.id, JobState::Done, &answered("好"));
        talk(&s).await;

        // another CLI is told the conversation
        let third = say(&s, req(AgentKind::Codex, "換我")).await.unwrap();
        assert!(!h.jobs.lock().unwrap()[&third.id].0.command.contains("resume"));
        let prompt = prompt_of(&s, &h, &third.id).await;
        assert!(prompt.contains("把驗證集重切") && prompt.contains("做好了") && prompt.contains("E3 待跑"));
    }

    #[tokio::test]
    async fn changed_files_without_a_note_are_said_and_a_bad_note_keeps_the_text() {
        let (_d, s, h) = app();
        let t = say(&s, req(AgentKind::Claude, "改一下")).await.unwrap();
        // the fake's repository always looks the same: the turn is made to have found another
        let mut stored = load(&s, SID).ok().unwrap();
        stored.before.as_mut().unwrap().head_sha = "0000000".into();
        save(&s, SID, &stored).ok().unwrap();
        set_job(&h, &t.id, JobState::Done, &answered("改好了"));
        assert_eq!(talk(&s).await.turns[0].doing, [NO_RECORD]);

        let t = say(&s, req(AgentKind::Claude, "看看")).await.unwrap();
        set_job(&h, &t.id, JobState::Done, &answered("沒改任何東西"));
        assert!(talk(&s).await.turns[1].doing.is_empty());

        let t = say(&s, req(AgentKind::Claude, "紀錄")).await.unwrap();
        set_job(&h, &t.id, JobState::Done, &answered("好\n```lore\n{oops\n```"));
        let turn = talk(&s).await.turns.remove(2);
        assert_eq!((turn.state, turn.error.as_str(), turn.doing.as_slice()), (TurnState::Done, "", [BAD_NOTE.to_string()].as_slice()));
        assert!(turn.text.contains("{oops"));
        assert_eq!(s.store.load_study(SID).unwrap().timeline.len(), 2);
    }

    #[tokio::test]
    async fn a_lost_connection_is_not_a_failure_and_a_failure_says_why() {
        let (_d, s, h) = app();
        let t = say(&s, req(AgentKind::Codex, "跑")).await.unwrap();
        *h.unreachable.lock().unwrap() = Some("連不上「gpu」".into());
        talk(&s).await;
        let chat = talk(&s).await;
        assert_eq!((chat.turns[0].state, chat.turns[0].doing.as_slice()), (TurnState::Running, [LOST.to_string()].as_slice()));
        assert!(halt(&s, &t.id).await.unwrap_err().contains("沒有停下來"));
        *h.unreachable.lock().unwrap() = None;
        assert!(talk(&s).await.turns[0].doing.is_empty());

        set_job(&h, &t.id, JobState::Failed, "bash: line 1: codex: command not found");
        let turn = talk(&s).await.turns.remove(0);
        assert!(turn.state == TurnState::Failed && turn.error.contains("一鍵安裝") && !turn.ended_at.is_empty(), "{turn:?}");

        let t = say(&s, req(AgentKind::Codex, "再跑")).await.unwrap();
        h.jobs.lock().unwrap().remove(&t.id);
        let turn = talk(&s).await.turns.remove(1);
        assert!(turn.state == TurnState::Failed && turn.error.contains("再送一次"), "{turn:?}");
    }

    #[tokio::test]
    async fn stop_keeps_what_was_said_and_frees_the_asked_block() {
        let (_d, s, h) = app();
        let mut r = req(AgentKind::Claude, "填測試集");
        r.block_id = "test".into();
        let t = say(&s, r).await.unwrap();
        set_job(&h, &t.id, JobState::Running, &json!({"type":"assistant","message":{"content":[{"type":"text","text":"做到一半"}]}}).to_string());
        let turn = halt(&s, &t.id).await.unwrap();
        assert_eq!((turn.state, turn.text.as_str(), turn.error.as_str()), (TurnState::Stopped, "做到一半", ""));
        let study = s.store.load_study(SID).unwrap();
        assert!(study.blocks.iter().all(|b| b.state.is_empty()));
        assert_eq!(halt(&s, &t.id).await.unwrap(), turn);
        assert!(halt(&s, "nope").await.is_err());

        // ended before the press: it is not called stopped
        let t = say(&s, req(AgentKind::Claude, "x")).await.unwrap();
        set_job(&h, &t.id, JobState::Done, &answered("早就好了"));
        assert_eq!(halt(&s, &t.id).await.unwrap().state, TurnState::Done);
    }

    #[tokio::test]
    async fn a_lost_host_does_not_lock_the_talk() {
        let (_d, s, h) = app();
        let t = say(&s, req(AgentKind::Claude, "x")).await.unwrap();
        let give_up = || async { stop(State(s.clone()), Path((SID.into(), t.id.clone())), Query(StopHow { give_up: true })).await.map(|j| j.0).map_err(|e| e.message) };
        *h.unreachable.lock().unwrap() = Some("連不上".into());
        assert!(halt(&s, &t.id).await.is_err());
        let turn = give_up().await.unwrap();
        assert!(turn.state == TurnState::Stopped && turn.doing.last().unwrap().contains("可能還在"), "{turn:?}");
        *h.unreachable.lock().unwrap() = None;
        assert!(say(&s, req(AgentKind::Claude, "y")).await.is_ok());
    }

    #[tokio::test]
    async fn nothing_is_started_or_recorded_when_it_cannot_be() {
        let (_d, s, h) = app();
        assert_eq!(say(&s, req(AgentKind::Claude, "  ")).await.unwrap_err().0, 400);
        let mut r = req(AgentKind::Claude, "x");
        r.model = "--dangerously-skip-permissions".into();
        assert_eq!(say(&s, r).await.unwrap_err().0, 400);
        *h.unreachable.lock().unwrap() = Some("連不上".into());
        // the start is lost and so is the look: recorded, so it is not sent twice
        assert_eq!(say(&s, req(AgentKind::Claude, "x")).await.unwrap().doing, [LOST]);
        *h.unreachable.lock().unwrap() = None;
        let turn = talk(&s).await.turns.remove(0);
        assert!(turn.state == TurnState::Failed && turn.error.contains("再送一次"), "{turn:?}");

        std::fs::write(file(&s, SID), "{broken").unwrap();
        assert_eq!(say(&s, req(AgentKind::Claude, "x")).await.unwrap_err().0, 500);
        assert_eq!(std::fs::read_to_string(file(&s, SID)).unwrap(), "{broken");
    }

    #[tokio::test]
    async fn a_timeline_that_cannot_be_written_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = lb_ssh::SystemHostBackend::with_ssh_dir(dir.path().join("ssh"));
        let host = HostConfig { kind: HostKind::LocalMac, ..lb_core::fake::sample_hosts()[0].clone() };
        let work = dir.path().join("w");
        let at = write_timeline(&hosts, &host, work.to_str().unwrap(), "# t").await.unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "# t");
        assert_eq!(std::fs::read_to_string(work.join(".lorelab/.gitignore")).unwrap(), "*\n");
        let blocked = dir.path().join("b");
        std::fs::create_dir(&blocked).unwrap();
        std::fs::write(blocked.join(".lorelab"), "a file").unwrap();
        assert_eq!(write_timeline(&hosts, &host, blocked.to_str().unwrap(), "# t").await, None);
    }

    #[tokio::test]
    async fn the_cli_is_in_use_exactly_while_its_job_runs() {
        let (dir, s, h) = app();
        let marks = dir.path().join("marks");
        let host = find_host(&s, "mac-local").ok().unwrap();
        h.start_job(&host, &JobSpec { id: "j".into(), command: "x".into(), ..Default::default() }).await.unwrap();
        let count = || std::fs::read_dir(&marks).map_or(0, |d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("cli-used-codex-")).count());
        let task = tokio::spawn(hold(marks.clone(), h.clone(), host.clone(), "j".into(), "codex", Duration::from_millis(5)));
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(count() == 1 && !task.is_finished() && !lore_llm::cli_updates::quiet(&marks, "codex"));
        set_job(&h, "j", JobState::Done, "");
        task.await.unwrap();
        assert_eq!(count(), 0);
    }

    #[tokio::test]
    async fn models_and_usage_answer_on_their_routes() {
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let (_d, s, _) = app();
        let get = async |uri: &str| {
            let res = routes().with_state(s.clone()).oneshot(axum::http::Request::get(uri).body(axum::body::Body::empty()).unwrap()).await.unwrap();
            let code = res.status().as_u16();
            (code, serde_json::from_slice::<serde_json::Value>(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or_default())
        };
        assert_eq!(get("/api/hosts/gpu-01/agents/claude/models").await.1.as_array().unwrap().len(), 4);
        // the fake prints nothing readable: an empty list and a note, not an error
        assert_eq!(get("/api/hosts/gpu-01/agents/codex/models").await, (200, json!([])));
        assert!(get("/api/hosts/gpu-01/agents/agy/usage").await.1["note"].as_str().unwrap().contains("agy usage"));
        assert!(get("/api/hosts/gpu-01/agents/claude/usage").await.1["note"].as_str().unwrap().contains("/usage"));
        assert_eq!(get("/api/hosts/none/agents/claude/models").await.0, 404);
        assert_eq!(get("/api/studies/study_seg_bench/chat").await, (200, json!({"turns": [], "progress": ""})));
        assert_eq!(get("/api/studies/none/chat").await.0, 404);
    }

    #[cfg(unix)]
    #[test]
    fn codex_usage_reads_only_the_limits_from_the_newest_session() {
        let home = tempfile::tempdir().unwrap();
        let day = home.path().join("sessions/2026/12/28");
        std::fs::create_dir_all(&day).unwrap();
        let line = |used: u32| format!("{}\n{}\n", json!({"type":"message","text":"秘密 \"rate_limits\":{}"}), json!({"payload":{"rate_limits":{"primary":{"used_percent":used,"window_minutes":300},"secondary":null},"other":{"a":1}}}));
        std::fs::write(day.join("old.jsonl"), line(11)).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(day.join("new.jsonl"), line(22) + &line(33)).unwrap();
        let out = std::process::Command::new("sh").args(["-c", CODEX_USAGE]).env("CODEX_HOME", home.path()).output().unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        assert!(!out.contains("秘密") && !out.contains("other"), "{out}");
        assert_eq!(agent::codex_usage(&out).windows[0].used_percent, 33.0);
    }
}
