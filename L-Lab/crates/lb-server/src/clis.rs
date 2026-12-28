//! The CLIs of a host against the ones on this Mac.
//!
//! | route | what |
//! |---|---|
//! | `GET /api/hosts/{hid}/clis` | `[HostCli]` |
//! | `POST /api/hosts/{hid}/clis/install` | `{ "ids": ["claude", …] }` (empty = all that are missing or differ) → [`CliInstall`] |
//! | `GET /api/hosts/{hid}/clis/install/{job}` | [`CliInstall`] |

use crate::{ApiError, Res, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use lb_core::jobs::{JobSpec, JobState, valid_id};
use lb_core::remote::{CliInstall, CliMatch, HostCli};
use lb_core::store::atomic_write;
use lb_core::types::{AgentStatus, HostConfig, HostKind};
use lb_ssh::shell_quote;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

/// One row of the table; a service on a host (a local model) is one more.
struct Cli {
    /// The command's name, and the row's id: lower-case letters only.
    id: &'static str,
    name: &'static str,
    /// The Mac's very version can be installed; else only the newest.
    exact: bool,
    login: &'static str,
    /// Used instead when `<id> login --help` names `--device-auth`; empty = none. A host has no browser.
    device_login: &'static str,
    /// sh, the body of `do_<id>`: put version `$1` there, or set `why` and return 1.
    /// No sudo ever: a password prompt in a job waits for ever.
    install: &'static str,
}

const CLAUDE_SH: &str = r#"  if command -v claude >/dev/null 2>&1; then
    claude install "$1" </dev/null || { why='claude install 失敗，看下面的紀錄'; return 1; }
  else
    command -v curl >/dev/null 2>&1 || { why='這台主機沒有 curl；裝好 curl 再按一次'; return 1; }
    s=$(curl -fsSL https://claude.ai/install.sh) || { why='抓不到安裝程式；確認主機連得到 claude.ai 再按一次'; return 1; }
    printf '%s\n' "$s" | bash -s "$1" || { why='安裝程式失敗，看下面的紀錄'; return 1; }
  fi
"#;

/// The link: the probe looks only at PATH and `~/.local/bin`, so without it a fresh codex reads as missing.
const CODEX_SH: &str = r#"  command -v npm >/dev/null 2>&1 || { why='這台主機沒有 npm；在終端機裝好 Node.js 再按一次'; return 1; }
  p=$(npm prefix -g 2>/dev/null </dev/null)
  if [ -n "$p" ] && writable "$p/lib/node_modules" && writable "$p/bin"; then
    npm install -g "@openai/codex@$1" </dev/null || { why='npm install 失敗，看下面的紀錄'; return 1; }
  else
    p="$HOME/.npm-global"
    npm install -g --prefix "$p" "@openai/codex@$1" </dev/null || { why='npm install 失敗，看下面的紀錄'; return 1; }
  fi
  l="$HOME/.local/bin/codex"
  if [ -x "$p/bin/codex" ] && mkdir -p "$HOME/.local/bin" && [ "$(cd "$p/bin" && pwd -P)" != "$(cd "$HOME/.local/bin" && pwd -P)" ]; then
    if [ -L "$l" ] || [ ! -e "$l" ]; then ln -sf "$p/bin/codex" "$l"; fi
  fi
"#;

const AGY_SH: &str = r#"  command -v agy >/dev/null 2>&1 || { why='這台主機沒有 agy；在終端機裝好，再重新檢查'; return 1; }
  agy update </dev/null || { why='agy update 失敗，看下面的紀錄'; return 1; }
"#;

const CLIS: [Cli; 3] = [
    Cli { id: "claude", name: "Claude Code", exact: true, login: "claude auth login", device_login: "", install: CLAUDE_SH },
    Cli { id: "codex", name: "Codex", exact: true, login: "codex login", device_login: "codex login --device-auth", install: CODEX_SH },
    Cli { id: "agy", name: "Antigravity", exact: false, login: "agy login", device_login: "", install: AGY_SH },
];

/// The folders `lb-ssh`'s `run_local` adds: a shell started by ssh does not have them.
const PATH_LINE: &str = "export PATH=\"/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin:$PATH\"\n";

fn gateway(message: String) -> ApiError {
    ApiError { status: StatusCode::BAD_GATEWAY, message }
}

/// `2.1.316 (Claude Code)`, `codex-cli 0.179.0`, `1.6.4` → the bare version.
fn bare_version(text: &str) -> Option<String> {
    text.split_whitespace().map(|w| w.strip_prefix('v').unwrap_or(w)).find(|w| w.contains('.') && valid_version(w)).map(String::from)
}

/// Only this goes into a script: no quote, no space, and it cannot be read as a flag.
fn valid_version(v: &str) -> bool {
    v.len() <= 64 && v.starts_with(|c: char| c.is_ascii_digit()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
}

/// A pattern for `pgrep -f` that finds `node …/<id>` and can never find the shell asking.
fn node_pattern(id: &str) -> String {
    let (first, rest) = id.split_at(1);
    format!("^([^ ]*/)?node ([^ ]*/)?[{first}]{rest}( |$)")
}

const BUSY_FN: &str = "busy() { pgrep -u \"$(id -u)\" -x \"$1\" >/dev/null 2>&1 || pgrep -u \"$(id -u)\" -f \"$2\" >/dev/null 2>&1; }\n";

/// A CLI that is running is left alone: replacing it can break the run in progress.
const INSTALL_HEAD: &str = r#"row() { printf '\nLORE:%s:%s\n' "$1" "$2"; }
writable() { d=$1; while [ ! -e "$d" ]; do d=$(dirname "$d"); done; [ -w "$d" ]; }
ver() { "$1" --version </dev/null 2>/dev/null | head -n 1 | tr ' \t' '\n\n' | sed -n 's/^v\{0,1\}\([0-9][0-9A-Za-z+-]*\.[0-9A-Za-z.+-]*\)$/\1/p' | head -n 1; }
one() {
  command -v pgrep >/dev/null 2>&1 || { row "$1" '沒有 pgrep，看不出是否正在執行；裝好 procps 再按一次'; return; }
  busy "$1" "$2" && { row "$1" '正在執行中，沒有更換；結束它再按一次'; return; }
  why=
  "do_$1" "$3" || { row "$1" "${why:-安裝失敗，看下面的紀錄}"; return; }
  hash -r
  got=$(ver "$1")
  if [ "$got" = "$3" ]; then row "$1" ok
  elif [ "$4" = 1 ]; then row "$1" "裝完是 ${got:-讀不到版本}，不是 $3；看看用到的是哪一份：$(command -v "$1")"
  else row "$1" "已更新到 ${got:-讀不到版本}，這台 Mac 是 $3；它只能裝最新版"
  fi
}
"#;

/// Each CLI in a shell of its own, so one that fails does not stop the others. Ends with one
/// `LORE:<id>:ok|<reason>` line each.
fn install_script(wants: &[(&Cli, &str)]) -> String {
    let mut s = format!("{BUSY_FN}{INSTALL_HEAD}");
    for (c, version) in wants {
        if !valid_version(version) {
            s.push_str(&format!("row {} '這台 Mac 的版本號看不懂，沒有安裝；在終端機執行 {0} --version 查看'\n", c.id));
            continue;
        }
        s.push_str(&format!("do_{}() {{\n{}}}\n( one {0} {} {} {} )\n", c.id, c.install, shell_quote(&node_pattern(c.id)), shell_quote(version), u8::from(c.exact)));
    }
    s.push_str("true\n");
    s
}

/// What `detect_agents` does not say: which are running there, and how to sign in. It only looks:
/// nothing but `--help` is run.
fn probe_script() -> String {
    let mut s = format!("{BUSY_FN}command -v pgrep >/dev/null 2>&1 || echo NOPGREP\n");
    for c in &CLIS {
        s.push_str(&format!("busy {0} {1} && echo BUSY:{0}\n", c.id, shell_quote(&node_pattern(c.id))));
        if !c.device_login.is_empty() {
            s.push_str(&format!("{0} login --help </dev/null 2>/dev/null | grep -q -e --device-auth && echo DEVICE:{0}\n", c.id));
        }
    }
    s.push_str("true");
    s
}

/// Under `sh`, whatever the login shell there is.
fn probe_command() -> String {
    format!("sh -c {}", shell_quote(&format!("{PATH_LINE}{}", probe_script())))
}

/// One side's answer about one CLI.
enum Seen {
    Unasked,
    Absent,
    /// `None` = it is there, its version cannot be read.
    Here(Option<String>, bool),
}

fn unasked(a: &AgentStatus) -> bool {
    // `detect_agents` gives an install hint only when it asked and found nothing
    !a.installed && a.install_hint.is_none()
}

fn seen(list: &[AgentStatus], id: &str) -> Seen {
    match list.iter().find(|a| a.kind.cli_name() == id) {
        None => Seen::Unasked,
        Some(a) if unasked(a) => Seen::Unasked,
        Some(a) if !a.installed => Seen::Absent,
        Some(a) => Seen::Here(a.version.as_deref().and_then(bare_version), a.logged_in),
    }
}

/// The rows of a host; `extra` = what [`probe_script`] printed, or why it was not run.
fn host_rows(here: &[AgentStatus], there: &[AgentStatus], extra: &Result<String, String>, is_mac: bool) -> Vec<HostCli> {
    let here = if is_mac { there } else { here };
    let said = |line: String| extra.as_ref().is_ok_and(|out| out.lines().any(|l| l.trim() == line));
    CLIS.iter()
        .map(|c| {
            let (mac, host) = (seen(here, c.id), seen(there, c.id));
            let mut notes: Vec<String> = Vec::new();
            let mut version = |s: &Seen, whose: &str| match s {
                Seen::Unasked => {
                    notes.push(format!("沒有檢查到{whose}的版本，請再檢查一次"));
                    String::new()
                }
                Seen::Here(None, _) => {
                    notes.push(format!("讀不到{whose}的版本號，請執行 {} --version 查看", c.id));
                    String::new()
                }
                Seen::Here(Some(v), _) => v.clone(),
                Seen::Absent => String::new(),
            };
            let there_v = version(&host, "這台主機");
            let here_v = if is_mac { there_v.clone() } else { version(&mac, "這台 Mac ") };
            let matches = match (&mac, &host) {
                (Seen::Absent, _) => CliMatch::NotHere,
                (Seen::Unasked, _) | (_, Seen::Unasked) => CliMatch::Unknown,
                (_, Seen::Absent) => CliMatch::Missing,
                _ if here_v.is_empty() || there_v.is_empty() => CliMatch::Unknown,
                _ if here_v == there_v => CliMatch::Same,
                _ => CliMatch::Differs,
            };
            if !c.exact && matches == CliMatch::Missing {
                notes.push("沒辦法自動安裝，請在那台主機的終端機裝好".into());
            }
            if !c.exact && matches == CliMatch::Differs {
                notes.push("只能更新到最新版，版本可能還是不同".into());
            }
            if extra.is_err() || said("NOPGREP".into()) {
                notes.push("沒有檢查到是否正在執行，請再檢查一次".into());
            }
            HostCli {
                id: c.id.into(),
                name: c.name.into(),
                here: here_v,
                there: there_v,
                matches,
                signed_in: match host {
                    Seen::Here(_, signed) if c.id != "agy" => Some(signed),
                    _ => None,
                },
                busy: said(format!("BUSY:{}", c.id)),
                exact: c.exact,
                login: if said(format!("DEVICE:{}", c.id)) { c.device_login } else { c.login }.into(),
                note: notes.join("；"),
            }
        })
        .collect()
}

fn find_host(s: &Shared, hid: &str) -> Result<HostConfig, ApiError> {
    s.store.list_hosts()?.into_iter().find(|h| h.id == hid).ok_or_else(|| ApiError::not_found("找不到這台主機，請重新整理主機清單"))
}

/// Nothing answered: that is the host, not three missing tools.
fn silent(host: &HostConfig, there: &[AgentStatus]) -> Option<ApiError> {
    there.iter().all(unasked).then(|| {
        let why: String = there.first().map(|a| a.detail.chars().take(120).collect()).unwrap_or_default();
        gateway(format!("連不上「{}」，請確認主機開著、SSH 設定正確後再檢查一次（{why}）", host.name))
    })
}

async fn probe(s: &Shared, host: &HostConfig) -> Result<Vec<HostCli>, ApiError> {
    let is_mac = host.kind == HostKind::LocalMac;
    let (here, there) = if is_mac {
        (Vec::new(), s.agents_backend.detect_agents(host).await)
    } else {
        let mac = s.store.ensure_local_mac_host()?.into_iter().find(|h| h.kind == HostKind::LocalMac).ok_or_else(|| ApiError::internal("主機清單裡沒有這台 Mac，請重新開啟 L-Lab"))?;
        tokio::join!(s.agents_backend.detect_agents(&mac), s.agents_backend.detect_agents(host))
    };
    if let Some(e) = silent(host, &there) {
        return Err(e);
    }
    let extra = match s.hosts_backend.exec_command(host, None, &probe_command()).await {
        Ok((0, out, _)) => Ok(out),
        Ok((code, _, _)) => Err(format!("exit {code}")),
        Err(e) => Err(e),
    };
    Ok(host_rows(&here, &there, &extra, is_mac))
}

/// The `LORE:<id>:…` lines of a job's output; what else is in there is the tools' own noise.
fn read_rows(log: &str, ids: &[&str]) -> BTreeMap<String, String> {
    let lines = log.lines().filter_map(|l| l.strip_prefix("LORE:")?.split_once(':'));
    lines.filter(|(id, _)| ids.contains(id)).map(|(id, r)| (id.to_string(), r.chars().take(300).collect())).collect()
}

async fn list(State(s): State<Shared>, Path(hid): Path<String>) -> Res<Vec<HostCli>> {
    let host = find_host(&s, &hid)?;
    Ok(Json(probe(&s, &host).await?))
}

// ───────────────────────────── one press of 一鍵安裝 ─────────────────────────────

/// The last press on each host, kept in `<local_dir>/clis_jobs.json`: the job outlives this app, and a
/// second press must find it instead of installing beside it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Pressed {
    job: String,
    /// What the job installs.
    ids: Vec<String>,
    /// Rows settled without the job.
    rows: BTreeMap<String, String>,
}

static PRESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static SEQ: AtomicU32 = AtomicU32::new(0);

fn presses(s: &Shared) -> BTreeMap<String, Pressed> {
    std::fs::read(s.store.local_dir.join("clis_jobs.json")).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

fn keep(s: &Shared, all: &BTreeMap<String, Pressed>) -> Result<(), ApiError> {
    let raw = serde_json::to_vec_pretty(all).map_err(|e| ApiError::internal(e.to_string()))?;
    atomic_write(&s.store.local_dir.join("clis_jobs.json"), &raw).map_err(|e| ApiError::internal(format!("寫不進安裝紀錄，請檢查磁碟空間（{e}）")))
}

/// The host was not reached, so its error says nothing about the job (as in `research.rs`).
fn no_answer(e: &str) -> bool {
    e.starts_with("連不上")
}

async fn read_job(s: &Shared, host: &HostConfig, press: &Pressed) -> CliInstall {
    let ids: Vec<&str> = match press.ids.is_empty() {
        true => CLIS.iter().map(|c| c.id).collect(),
        false => press.ids.iter().map(String::as_str).collect(),
    };
    let (running, said, unsaid, log) = match s.hosts_backend.job_status(host, &press.job, 4000).await {
        Ok(st) => {
            let unsaid = match st.state {
                JobState::Running => "",
                JobState::Interrupted => "安裝中斷了，請再按一次",
                _ => "沒有回報結果，看紀錄後再按一次",
            };
            (st.state == JobState::Running, read_rows(&st.log, &ids), unsaid, st.log)
        }
        // not knowing is not a failure
        Err(e) if no_answer(&e) => (true, BTreeMap::new(), "", format!("連線中斷，還不知道裝得如何；連上後會再讀一次（{e}）")),
        Err(e) => (false, BTreeMap::new(), "找不到這次安裝的紀錄，請再按一次", e),
    };
    let mut rows = press.rows.clone();
    // a job nobody here remembers has only the rows its output names
    rows.extend(press.ids.iter().map(|id| (id.clone(), unsaid.to_string())));
    rows.extend(said);
    CliInstall { job: press.job.clone(), running, rows, log }
}

/// Start the job for what `found` says is to be done; `ids` empty = all that are missing or differ.
async fn start(s: &Shared, host: &HostConfig, found: &[HostCli], ids: &[String]) -> Result<CliInstall, ApiError> {
    let asked = !ids.is_empty();
    let mut press = Pressed::default();
    let mut wants: Vec<(&Cli, &str)> = Vec::new();
    for c in CLIS.iter().filter(|c| !asked || ids.iter().any(|i| i == c.id)) {
        let Some(row) = found.iter().find(|r| r.id == c.id) else { continue };
        let settled = match row.matches {
            CliMatch::Same if asked => "ok",
            CliMatch::NotHere if asked => "這台 Mac 沒有裝，沒有版本可對齊；先在這台 Mac 裝好",
            CliMatch::Same | CliMatch::NotHere => continue,
            CliMatch::Unknown if !asked || row.here.is_empty() => "讀不到版本，沒有安裝；請重新檢查",
            CliMatch::Differs | CliMatch::Missing | CliMatch::Unknown => {
                wants.push((c, &row.here));
                continue;
            }
        };
        press.rows.insert(c.id.into(), settled.into());
    }
    if wants.is_empty() {
        let log = if press.rows.is_empty() { "沒有需要安裝或更新的工具".into() } else { String::new() };
        return Ok(CliInstall { job: String::new(), running: false, rows: press.rows, log });
    }
    press.job = format!("clis_{}_{}", chrono::Utc::now().timestamp_millis(), SEQ.fetch_add(1, Ordering::Relaxed));
    press.ids = wants.iter().map(|(c, _)| c.id.to_string()).collect();
    let job = JobSpec { id: press.job.clone(), cwd: String::new(), command: format!("{PATH_LINE}{}", install_script(&wants)), env: BTreeMap::new() };
    // written before the launch: the answer can be lost after the job started
    let before = presses(s);
    let mut after = before.clone();
    after.insert(host.id.clone(), press.clone());
    keep(s, &after)?;
    if let Err(e) = s.hosts_backend.start_job(host, &job).await {
        if s.hosts_backend.job_status(host, &job.id, 1).await.is_err_and(|x| !no_answer(&x)) {
            keep(s, &before)?;
            return Err(gateway(format!("沒有開始安裝：{e}")));
        }
    }
    Ok(read_job(s, host, &press).await)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct InstallReq {
    ids: Vec<String>,
}

async fn install(State(s): State<Shared>, Path(hid): Path<String>, Json(req): Json<InstallReq>) -> Res<CliInstall> {
    let host = find_host(&s, &hid)?;
    if host.kind == HostKind::LocalMac {
        return Err(ApiError::bad("這台 Mac 是版本的依據，請選遠端主機"));
    }
    if let Some(id) = req.ids.iter().find(|id| !CLIS.iter().any(|c| c.id == id.as_str())) {
        return Err(ApiError::bad(format!("不認得這個工具：{}，請重新整理清單", id.chars().take(40).collect::<String>())));
    }
    let _one = PRESS.lock().await;
    if let Some(press) = presses(&s).get(&host.id) {
        let now = read_job(&s, &host, press).await;
        if now.running {
            return Ok(Json(now));
        }
    }
    let found = probe(&s, &host).await?;
    Ok(Json(start(&s, &host, &found, &req.ids).await?))
}

async fn install_status(State(s): State<Shared>, Path((hid, job)): Path<(String, String)>) -> Res<CliInstall> {
    let host = find_host(&s, &hid)?;
    if !job.starts_with("clis_") || !valid_id(&job) {
        return Err(ApiError::bad("這不是安裝工作的編號，請重新按一次一鍵安裝"));
    }
    let press = presses(&s).remove(&host.id).filter(|p| p.job == job).unwrap_or(Pressed { job, ..Default::default() });
    Ok(Json(read_job(&s, &host, &press).await))
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/hosts/{hid}/clis", get(list))
        .route("/api/hosts/{hid}/clis/install", post(install))
        .route("/api/hosts/{hid}/clis/install/{job}", get(install_status))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lb_core::traits::AgentBackend;
    use lb_core::types::AgentKind;

    fn status(kind: AgentKind, installed: bool, version: &str, logged_in: bool, asked: bool) -> AgentStatus {
        AgentStatus {
            kind,
            name: String::new(),
            host_id: "h".into(),
            installed,
            version: (!version.is_empty()).then(|| version.to_string()),
            logged_in,
            account_hint: None,
            models: vec![],
            binary_path: None,
            detail: String::new(),
            install_hint: (asked && !installed).then(|| "x".to_string()),
            login_hint: None,
        }
    }

    fn got(kind: AgentKind, version: &str) -> AgentStatus {
        status(kind, true, version, true, true)
    }

    #[test]
    fn a_version_line_gives_the_bare_version() {
        for (text, want) in [("2.1.316 (Claude Code)", "2.1.316"), ("codex-cli 0.179.0", "0.179.0"), ("1.6.4", "1.6.4"), ("v3.0.0-beta.1", "3.0.0-beta.1")] {
            assert_eq!(bare_version(text).as_deref(), Some(want), "{text}");
        }
        for text in ["", "command not found", "2", "1.0';rm", "-1.0"] {
            assert_eq!(bare_version(text), None, "{text}");
        }
    }

    #[test]
    fn every_match_between_the_mac_and_a_host() {
        let mac = [got(AgentKind::Claude, "2.1.316 (Claude Code)"), got(AgentKind::Codex, "codex-cli 0.179.0"), got(AgentKind::Agy, "1.6.4")];
        let there = [got(AgentKind::Claude, "2.1.316 (Claude Code)"), status(AgentKind::Codex, true, "codex-cli 0.100.0", false, true), status(AgentKind::Agy, false, "", false, true)];
        let r = host_rows(&mac, &there, &Ok("BUSY:codex\necho BUSY:claude\n".into()), false);
        assert_eq!(r.iter().map(|x| (x.id.as_str(), x.matches)).collect::<Vec<_>>(), [("claude", CliMatch::Same), ("codex", CliMatch::Differs), ("agy", CliMatch::Missing)]);
        assert_eq!((r[1].here.as_str(), r[1].there.as_str()), ("0.179.0", "0.100.0"));
        assert_eq!(r.iter().map(|x| x.busy).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!(r.iter().map(|x| x.signed_in).collect::<Vec<_>>(), [Some(true), Some(false), None]);
        assert_eq!(r.iter().map(|x| x.exact).collect::<Vec<_>>(), [true, true, false]);
        assert!(r[2].note.contains("終端機"), "{}", r[2].note);

        let none = [status(AgentKind::Claude, false, "", false, true), got(AgentKind::Codex, "weird"), got(AgentKind::Agy, "1.7.0")];
        let r = host_rows(&none, &there, &Ok(String::new()), false);
        assert_eq!(r.iter().map(|x| x.matches).collect::<Vec<_>>(), [CliMatch::NotHere, CliMatch::Unknown, CliMatch::Missing]);
        assert!(r[1].note.contains("讀不到"), "{}", r[1].note);

        let r = host_rows(&[], &none, &Ok(String::new()), true);
        assert_eq!(r.iter().map(|x| x.matches).collect::<Vec<_>>(), [CliMatch::NotHere, CliMatch::Unknown, CliMatch::Same]);
        assert_eq!((r[2].here.as_str(), r[2].signed_in), ("1.7.0", None));
    }

    #[test]
    fn a_probe_that_failed_is_unknown_and_never_missing() {
        let mac = [got(AgentKind::Claude, "2.1.0"), got(AgentKind::Codex, "0.1.0"), got(AgentKind::Agy, "1.0.0")];
        let there = [got(AgentKind::Claude, "2.1.0"), status(AgentKind::Codex, false, "", false, false), got(AgentKind::Agy, "1.0.0")];
        let r = host_rows(&mac, &there, &Err("x".into()), false);
        assert_eq!(r.iter().map(|x| x.matches).collect::<Vec<_>>(), [CliMatch::Same, CliMatch::Unknown, CliMatch::Same]);
        assert!(r[1].note.contains("沒有檢查到這台主機"), "{}", r[1].note);
        assert!(r.iter().all(|x| !x.busy && x.note.contains("是否正在執行")));
    }

    #[tokio::test]
    async fn a_host_that_cannot_be_reached_is_an_error_and_not_three_missing_tools() {
        let ssh = std::sync::Arc::new(lb_ssh::SystemHostBackend::with_ssh_dir("unused".into()));
        let mut host = lb_core::fake::sample_hosts()[1].clone();
        // no address: refused before any process is run
        host.address = String::new();
        let there = lb_agent::SystemAgentBackend::new(ssh).detect_agents(&host).await;
        let e = silent(&host, &there).unwrap();
        assert!(e.status == StatusCode::BAD_GATEWAY && e.message.starts_with("連不上"), "{}", e.message);
        assert!(silent(&host, &[got(AgentKind::Claude, "1.0"), status(AgentKind::Codex, false, "", false, false)]).is_none());
    }

    fn cli(id: &str) -> &'static Cli {
        CLIS.iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn the_install_commands_are_exactly_these() {
        let s = install_script(&[(cli("claude"), "2.1.316"), (cli("codex"), "0.179.0"), (cli("agy"), "1.6.4")]);
        assert!(s.starts_with(&format!("{BUSY_FN}{INSTALL_HEAD}do_claude() {{\n{CLAUDE_SH}}}\n( one claude '^([^ ]*/)?node ([^ ]*/)?[c]laude( |$)' '2.1.316' 1 )\n")), "{s}");
        assert!(s.ends_with(&format!("do_codex() {{\n{CODEX_SH}}}\n( one codex '^([^ ]*/)?node ([^ ]*/)?[c]odex( |$)' '0.179.0' 1 )\ndo_agy() {{\n{AGY_SH}}}\n( one agy '^([^ ]*/)?node ([^ ]*/)?[a]gy( |$)' '1.6.4' 0 )\ntrue\n")), "{s}");
        for line in [
            r#"claude install "$1" </dev/null"#,
            r#"s=$(curl -fsSL https://claude.ai/install.sh)"#,
            r#"printf '%s\n' "$s" | bash -s "$1""#,
            r#"npm install -g "@openai/codex@$1""#,
            r#"npm install -g --prefix "$p" "@openai/codex@$1""#,
            r#"p="$HOME/.npm-global""#,
            "agy update </dev/null",
        ] {
            assert!(s.contains(line), "{line}");
        }
        assert!(!s.contains("sudo ") && !s.contains("export PATH"), "{s}");
    }

    /// A host made of fakes: nothing but them and a few shell tools can be found on its PATH.
    struct Host(tempfile::TempDir);

    impl Host {
        fn new() -> Self {
            let h = Self(tempfile::tempdir().unwrap());
            for d in ["bin", "tools", "home/.local/bin", "global/bin", "global/lib/node_modules"] {
                std::fs::create_dir_all(h.path(d)).unwrap();
            }
            for tool in ["sh", "bash", "head", "tr", "sed", "id", "mkdir", "ln", "cat", "dirname", "chmod", "touch", "grep"] {
                let from = ["/bin", "/usr/bin"].iter().map(|d| std::path::Path::new(d).join(tool)).find(|p| p.exists()).unwrap();
                std::os::unix::fs::symlink(from, h.path("tools").join(tool)).unwrap();
            }
            h.fake("bin/pgrep", r#"case "$*" in *"-x $BUSY") exit 0;; esac; exit 1"#);
            h
        }

        fn path(&self, p: &str) -> std::path::PathBuf {
            self.0.path().join(p)
        }

        fn fake(&self, at: &str, body: &str) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(self.path(at), format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(self.path(at), std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// `claude install X` and the installer leave a `claude` that says X.
        fn claude(&self, at: &str, version: &str) {
            self.fake(at, &format!(r#"if [ "$1" = install ]; then echo "$2" > "$HOME/v"; elif [ -f "$HOME/v" ]; then echo "$(cat "$HOME/v") (Claude Code)"; else echo '{version} (Claude Code)'; fi"#));
        }

        fn npm(&self) {
            self.fake("bin/npm", r#"if [ "$1 $2" = "prefix -g" ]; then echo "$NPM_PREFIX"; exit; fi
p=$NPM_PREFIX; [ "$3" = --prefix ] && { p=$4; shift 2; }
echo "$3" >> "$HOME/npm.log"; mkdir -p "$p/bin"
printf '#!/bin/sh\necho codex-cli %s\n' "${3##*@}" > "$p/bin/codex"; chmod +x "$p/bin/codex""#);
        }

        fn run(&self, script: &str, busy: &str) -> (BTreeMap<String, String>, String) {
            let log = self.sh(script, busy);
            (read_rows(&log, &["claude", "codex", "agy"]), log)
        }

        fn sh(&self, script: &str, busy: &str) -> String {
            let dirs = ["bin", "home/.local/bin", "global/bin", "home/.npm-global/bin", "tools"].map(|d| self.path(d).to_string_lossy().into_owned());
            let out = std::process::Command::new("/bin/sh")
                .args(["-c", script])
                .env_clear()
                .env("PATH", dirs.join(":"))
                .env("HOME", self.path("home"))
                .env("NPM_PREFIX", self.path("global"))
                .env("BUSY", busy)
                .current_dir(self.0.path())
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{log}");
            log
        }
    }

    #[test]
    fn under_sh_each_cli_is_installed_and_checked_on_its_own() {
        let h = Host::new();
        h.claude("bin/claude", "2.0.0");
        h.npm();
        let all = install_script(&[(cli("claude"), "2.1.316"), (cli("codex"), "0.179.0"), (cli("agy"), "1.6.4")]);
        let (rows, log) = h.run(&all, "nobody");
        assert_eq!((rows["claude"].as_str(), rows["codex"].as_str()), ("ok", "ok"), "{log}");
        assert!(rows["agy"].contains("沒有 agy") && rows["agy"].contains("終端機"), "{log}");
        // the global folder is writable: nothing went beside it
        assert!(h.path("global/bin/codex").exists() && !h.path("home/.npm-global").exists());

        // one that is running is left as it is; a failing one does not stop the next; agy only gets the newest
        let h = Host::new();
        h.claude("bin/claude", "2.0.0");
        h.fake("bin/agy", r#"[ "$1" = update ] && exit 0; echo 1.7.0"#);
        let (rows, log) = h.run(&all, "claude");
        assert!(rows["claude"].contains("正在執行") && !h.path("home/v").exists(), "{log}");
        assert!(rows["codex"].contains("沒有 npm"), "{log}");
        assert!(rows["agy"].contains("1.7.0") && rows["agy"].contains("只能裝最新版"), "{log}");

        // `install` said fine and changed nothing: not ok
        h.fake("bin/claude", "echo '2.0.0 (Claude Code)'");
        let (rows, _) = h.run(&install_script(&[(cli("claude"), "2.1.316")]), "nobody");
        assert!(rows["claude"].contains("裝完是 2.0.0"), "{rows:?}");
        h.fake("bin/claude", "exit 1");
        h.fake("bin/agy", r#"[ "$1" = update ] && exit 0; echo 1.6.4"#);
        let (rows, _) = h.run(&all, "nobody");
        assert!(rows["claude"].contains("claude install 失敗"), "{rows:?}");
        assert_eq!(rows["agy"], "ok");
    }

    #[test]
    fn under_sh_what_is_absent_is_installed_where_the_user_can_write() {
        use std::os::unix::fs::PermissionsExt;
        let h = Host::new();
        h.npm();
        // the fake installer script: leaves a claude of the asked version in ~/.local/bin
        h.fake("bin/curl", r#"echo "$*" >> "$HOME/curl.log"
cat <<'INSTALLER'
printf '#!/bin/sh\necho %s\n' "$1" > "$HOME/.local/bin/claude"; chmod +x "$HOME/.local/bin/claude"
INSTALLER"#);
        std::fs::set_permissions(h.path("global/bin"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let script = install_script(&[(cli("claude"), "2.1.316"), (cli("codex"), "0.179.0")]);
        let (rows, log) = h.run(&script, "nobody");
        std::fs::set_permissions(h.path("global/bin"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((rows["claude"].as_str(), rows["codex"].as_str()), ("ok", "ok"), "{log}");
        assert_eq!(std::fs::read_to_string(h.path("home/curl.log")).unwrap(), "-fsSL https://claude.ai/install.sh\n");
        assert_eq!(std::fs::read_link(h.path("home/.local/bin/codex")).unwrap(), h.path("home/.npm-global/bin/codex"));
        assert!(!h.path("global/bin/codex").exists());

        let h = Host::new();
        h.fake("bin/curl", "exit 6");
        let (rows, _) = h.run(&install_script(&[(cli("claude"), "2.1.316")]), "nobody");
        assert!(rows["claude"].contains("抓不到安裝程式"), "{rows:?}");
    }

    #[test]
    fn a_hostile_version_never_reaches_the_shell() {
        let h = Host::new();
        h.claude("bin/claude", "2.0.0");
        for bad in ["1.0'; touch pwned; '", "$(touch pwned)", "1.0 x", "-h", ""] {
            let s = install_script(&[(cli("codex"), bad), (cli("claude"), "2.1.316")]);
            assert!(!s.contains("pwned") && !s.contains("do_codex"), "{s}");
            let (rows, _) = h.run(&s, "nobody");
            assert!(rows["codex"].contains("版本號看不懂"), "{rows:?}");
            assert_eq!(rows["claude"], "ok");
        }
        assert!(!h.path("pwned").exists());
    }

    // ── the job ──

    fn app() -> (tempfile::TempDir, Shared, std::sync::Arc<lb_core::fake::FakeHostBackend>) {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let shared = crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap();
        let hosts = std::sync::Arc::new(lb_core::fake::FakeHostBackend::default());
        let mut st = std::sync::Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
        st.hosts_backend = hosts.clone();
        (dir, std::sync::Arc::new(st), hosts)
    }

    fn found(claude: CliMatch, codex: CliMatch, agy: CliMatch) -> Vec<HostCli> {
        [("claude", claude, "2.1.316"), ("codex", codex, "0.179.0"), ("agy", agy, "1.6.4")]
            .map(|(id, matches, here)| HostCli { id: id.into(), matches, here: here.into(), ..Default::default() })
            .into()
    }

    fn rows(r: &CliInstall) -> Vec<(&str, &str)> {
        r.rows.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    async fn press(s: &Shared, ids: &[&str]) -> Result<CliInstall, ApiError> {
        let req = InstallReq { ids: ids.iter().map(|i| i.to_string()).collect() };
        install(State(s.clone()), Path("gpu-01".into()), Json(req)).await.map(|j| j.0)
    }

    async fn read(s: &Shared, job: &str) -> CliInstall {
        install_status(State(s.clone()), Path(("gpu-01".into(), job.into()))).await.ok().unwrap().0
    }

    #[tokio::test]
    async fn one_job_per_host_and_its_rows_come_from_its_log() {
        let (_d, s, hosts) = app();
        let host = find_host(&s, "gpu-01").ok().unwrap();
        let first = start(&s, &host, &found(CliMatch::Missing, CliMatch::Differs, CliMatch::Same), &[]).await.ok().unwrap();
        assert!(first.running && first.job.starts_with("clis_"), "{first:?}");
        assert_eq!(rows(&first), [("claude", ""), ("codex", "")]);
        let command = hosts.jobs.lock().unwrap()[&first.job].0.command.clone();
        assert_eq!(command, format!("{PATH_LINE}{}", install_script(&[(cli("claude"), "2.1.316"), (cli("codex"), "0.179.0")])));

        // a second press is the same job
        assert_eq!(press(&s, &["agy"]).await.ok().unwrap().job, first.job);
        assert_eq!(hosts.jobs.lock().unwrap().len(), 1);

        let log = |text: &str, state| {
            let mut jobs = hosts.jobs.lock().unwrap();
            let st = &mut jobs.get_mut(&first.job).unwrap().1;
            (st.log, st.state) = (text.into(), state);
        };
        log("noise\nLORE:claude:ok\nLORE:rm:ok\n  LORE:codex:ok\n", JobState::Running);
        let r = read(&s, &first.job).await;
        assert_eq!((r.running, rows(&r)), (true, vec![("claude", "ok"), ("codex", "")]));

        *hosts.unreachable.lock().unwrap() = Some("連不上「x」".into());
        let r = read(&s, &first.job).await;
        assert!(r.running && r.log.contains("連線中斷"), "{r:?}");
        assert_eq!(press(&s, &[]).await.ok().unwrap().job, first.job);
        *hosts.unreachable.lock().unwrap() = None;

        log("LORE:claude:ok\nLORE:codex:沒有 npm\n", JobState::Done);
        let r = read(&s, &first.job).await;
        assert_eq!((r.running, rows(&r)), (false, vec![("claude", "ok"), ("codex", "沒有 npm")]));
        log("LORE:claude:ok\n", JobState::Interrupted);
        assert!(read(&s, &first.job).await.rows["codex"].contains("中斷"));
        hosts.jobs.lock().unwrap().clear();
        let r = read(&s, &first.job).await;
        assert!(!r.running && r.rows["claude"].contains("找不到"), "{r:?}");
    }

    #[tokio::test]
    async fn only_what_is_missing_or_differs_and_nothing_is_dropped_silently() {
        let (_d, s, hosts) = app();
        let host = find_host(&s, "gpu-01").ok().unwrap();
        let r = start(&s, &host, &found(CliMatch::Same, CliMatch::NotHere, CliMatch::Same), &[]).await.ok().unwrap();
        assert!(r.job.is_empty() && !r.running && r.rows.is_empty() && r.log.contains("沒有需要"), "{r:?}");
        let r = start(&s, &host, &found(CliMatch::Unknown, CliMatch::Same, CliMatch::Same), &[]).await.ok().unwrap();
        assert!(r.job.is_empty() && r.rows["claude"].contains("讀不到版本"), "{r:?}");
        let ids: Vec<String> = ["claude", "codex", "agy"].map(String::from).into();
        let r = start(&s, &host, &found(CliMatch::Same, CliMatch::NotHere, CliMatch::Unknown), &ids).await.ok().unwrap();
        assert_eq!((r.rows["claude"].as_str(), r.rows["agy"].as_str()), ("ok", ""));
        assert!(r.rows["codex"].contains("這台 Mac 沒有裝"), "{r:?}");
        assert_eq!(hosts.jobs.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_launch_that_was_not_confirmed_stays_and_one_that_failed_does_not() {
        let (_d, s, hosts) = app();
        let host = find_host(&s, "gpu-01").ok().unwrap();
        let want = found(CliMatch::Missing, CliMatch::Same, CliMatch::Same);
        *hosts.cut_at_start.lock().unwrap() = true;
        let r = start(&s, &host, &want, &[]).await.ok().unwrap();
        assert!(r.running && r.log.contains("連線中斷"), "{r:?}");
        assert_eq!(presses(&s)["gpu-01"].job, r.job);

        let (_d, s, hosts) = app();
        *hosts.unreachable.lock().unwrap() = Some("「x」找不到 tmux，請先安裝".into());
        let e = start(&s, &host, &want, &[]).await.err().unwrap();
        assert!(e.status == StatusCode::BAD_GATEWAY && e.message.contains("tmux"), "{}", e.message);
        assert!(presses(&s).is_empty());
    }

    #[tokio::test]
    async fn the_routes_take_only_known_tools_on_a_remote_host() {
        use tower::ServiceExt;
        let (_d, s, hosts) = app();
        let send = |method: &str, uri: &str, body: &str| {
            let req = axum::http::Request::builder().method(method).uri(uri).header("content-type", "application/json").body(axum::body::Body::from(body.to_string())).unwrap();
            routes().with_state(s.clone()).oneshot(req)
        };
        for (method, uri, body, want) in [
            ("POST", "/api/hosts/gpu-01/clis/install", r#"{"ids":["claude; rm"]}"#, 400),
            ("POST", "/api/hosts/mac-local/clis/install", "{}", 400),
            ("POST", "/api/hosts/nope/clis/install", "{}", 404),
            ("GET", "/api/hosts/gpu-01/clis/install/E3_run", "", 400),
            ("GET", "/api/hosts/gpu-01/clis/install/clis_1_0", "", 200),
            ("GET", "/api/hosts/gpu-01/clis", "", 200),
            // the mock's two sides are alike, so there is nothing to install
            ("POST", "/api/hosts/gpu-01/clis/install", "{}", 200),
        ] {
            assert_eq!(send(method, uri, body).await.unwrap().status().as_u16(), want, "{method} {uri}");
        }
        assert!(hosts.jobs.lock().unwrap().is_empty());
    }

    // ── signing in ──

    #[test]
    fn codex_signs_in_with_a_device_code_when_its_help_has_it() {
        let mac = [got(AgentKind::Claude, "1.0"), got(AgentKind::Codex, "1.0"), got(AgentKind::Agy, "1.0")];
        for (help, want) in [("      --device-auth", "codex login --device-auth"), ("      --api-key", "codex login")] {
            let h = Host::new();
            for tool in ["claude", "codex", "agy"] {
                h.fake(&format!("bin/{tool}"), &format!(r#"echo "{tool} $*" >> "$HOME/ran"; echo '{help}'"#));
            }
            let out = h.sh(&probe_script(), "agy");
            // looked, never signed in
            assert_eq!(std::fs::read_to_string(h.path("home/ran")).unwrap(), "codex login --help\n");
            let r = host_rows(&mac, &mac, &Ok(out), false);
            assert_eq!(r.iter().map(|x| x.login.as_str()).collect::<Vec<_>>(), ["claude auth login", want, "agy login"]);
            assert_eq!(r.iter().map(|x| x.busy).collect::<Vec<_>>(), [false, false, true]);
        }
    }
}
