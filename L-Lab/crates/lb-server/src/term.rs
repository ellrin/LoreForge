//! Real terminals: a pseudo-terminal per tab, on this Mac or through `ssh -tt`.
//!
//! | route | what |
//! |---|---|
//! | `GET /api/terms` | `[TermTab]` |
//! | `GET /api/terms/sessions?host_id=` | `[string]`, the tmux sessions there that can be taken up |
//! | `POST /api/terms` | [`TermOpen`] → [`TermTab`] |
//! | `DELETE /api/terms/{id}` | closes the tab; `?end=1` also ends its tmux session |
//! | `GET /api/terms/{id}/ws` | WebSocket. Out: binary frames, the terminal's bytes (first what was on screen). In: binary = typed bytes, text = `{"cols":80,"rows":24}` |

use crate::{ApiError, AppState, Res, Shared, find_host};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use lb_core::remote::{TermOpen, TermTab};
use lb_core::types::{HostConfig, HostKind};
use lb_ssh::{shell_quote, shell_quote_path};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::{self, error::RecvError};

/// What a new browser is shown of a tab.
const RING: usize = 256 * 1024;
/// Each tab holds a process (and on a host an SSH connection); without a bound a looping page fills the machine.
const MAX_TABS: usize = 20;
/// Said by the far script just before it hands over to tmux or the shell.
const READY: &[u8] = b"\x1b]7770;ready\x07";
const NO_TMUX: &[u8] = b"\x1b]7770;no-tmux\x07";
/// A non-interactive SSH shell does not see the folders where tmux and the CLIs are often installed.
const FAR_PATH: &str = "PATH=\"/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin:$PATH\"; export PATH\n";

// ── the command of a tab ────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
struct Launch {
    argv: Vec<String>,
    /// This Mac only; `None` = home.
    cwd: Option<PathBuf>,
    /// The tmux session; empty = it ends with the tab.
    session: String,
    remote: bool,
}

/// `#` is refused because tmux expands `#(command)` in a session name and runs it.
fn valid_session(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 64 && !name.starts_with(['-', '=']) && !name.chars().any(|c| c.is_control() || matches!(c, '#' | ':' | '.'))
}

fn random_hex() -> String {
    use std::hash::{BuildHasher, Hasher};
    format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())
}

fn fresh_session() -> String {
    format!("lore_{}", &random_hex()[..8])
}

fn expand_home(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.to_path_buf(),
        None => home.join(path),
    }
}

/// `taken` = a session to take up again (empty = a new one, named `fresh`).
fn local_launch(shell: &str, has_tmux: bool, cwd: &str, taken: &str, fresh: &str, home: &Path) -> Result<Launch, String> {
    let cwd = match cwd.trim() {
        "" => None,
        c => {
            let dir = expand_home(c, home);
            // the PTY library would quietly open home instead
            if !dir.is_dir() {
                return Err(format!("這台 Mac 上沒有資料夾 {c}，請換一個路徑"));
            }
            Some(dir)
        }
    };
    let (argv, session) = if has_tmux {
        let session = if taken.is_empty() { fresh } else { taken };
        {
            let own = if taken.is_empty() { OWN_LOOK.as_slice() } else { &[] };
            (["tmux", "new-session", "-A", "-s", session].iter().chain(own).map(|a| a.to_string()).collect(), session.to_string())
        }
    } else if taken.is_empty() {
        (vec![shell.to_string(), "-l".into()], String::new())
    } else {
        return Err("這台 Mac 找不到 tmux，接不回工作階段；請開新的終端機".into());
    };
    Ok(Launch { argv, cwd, session, remote: false })
}

/// For a session L-Lab makes itself, never for one the author set up: no status line (the tab says it),
/// and the mouse, or the wheel cannot reach what has scrolled away.
const OWN_LOOK: [&str; 8] = [";", "set", "status", "off", ";", "set", "mouse", "on"];

/// What the far login shell is given: wrapped in `sh` because that shell may be fish.
fn for_far(script: &str) -> String {
    format!("sh -c {}", shell_quote(script))
}

fn far_script(cwd: &str, session: &str, taken: bool) -> String {
    let mut s = String::from(FAR_PATH);
    if !cwd.trim().is_empty() {
        // it waits: tmux takes over the whole screen at once, and the line would never be seen
        s.push_str(&format!("cd {} 2>/dev/null || {{ printf '%s\\n' {}; read _; }}\n", shell_quote_path(cwd), shell_quote("[L-Lab] 進不去指定的資料夾，按 Enter 改在家目錄開")));
    }
    s.push_str("case ${LC_ALL:-${LC_CTYPE:-$LANG}} in *[Uu][Tt][Ff]*8*) ;; *) LANG=C.UTF-8; export LANG ;; esac\n");
    s.push_str(&format!("if command -v tmux >/dev/null 2>&1; then printf '\\033]7770;ready\\007'; exec tmux new-session -A -s {}{}; fi\n", shell_quote(session), if taken { String::new() } else { OWN_LOOK.map(|a| format!(" {}", shell_quote(a))).concat() }));
    s.push_str("printf '\\033]7770;no-tmux\\007'\n");
    if taken {
        s.push_str(&format!("printf '%s\\n' {}\n", shell_quote("[L-Lab] 那台主機沒有 tmux，接不回；這是新的終端機")));
    }
    s.push_str("printf '\\033]7770;ready\\007'; exec \"${SHELL:-/bin/sh}\" -l\n");
    s
}

/// The same options as the app's other SSH calls (`lb-ssh`), but no BatchMode: a password or host-key
/// question must be answerable in the terminal. `has_tmux` `None` = the host could not be asked yet.
fn remote_launch(host: &HostConfig, cwd: &str, taken: &str, fresh: &str, has_tmux: Option<bool>, home: &Path) -> Result<Launch, String> {
    let (address, user) = (host.address.trim(), host.user.trim());
    if address.is_empty() {
        return Err("這台主機還沒填位址，請先到連線設定填好".into());
    }
    let target = if user.is_empty() { address.to_string() } else { format!("{user}@{address}") };
    // ssh would read it as an option (`-oProxyCommand=…` runs a command here)
    if target.starts_with('-') {
        return Err("主機位址或帳號不能用 - 開頭，請到連線設定改掉".into());
    }
    let mut argv: Vec<String> = ["ssh", "-tt", "-o", "ConnectTimeout=6", "-o", "StrictHostKeyChecking=accept-new"].map(String::from).to_vec();
    // a password typed here also opens the way for everything that cannot ask for one
    argv.extend(lb_ssh::mux::open_args(host));
    if host.port != 0 && host.port != 22 {
        argv.extend(["-p".into(), host.port.to_string()]);
    }
    let key = host.ssh_key_path.trim();
    if !key.is_empty() {
        let key = if key == "~" || key.starts_with("~/") { expand_home(key, home) } else { PathBuf::from(key) };
        if key.exists() {
            argv.extend(["-i".into(), key.to_string_lossy().into_owned()]);
        }
    }
    if !host.jump_host.trim().is_empty() {
        argv.extend(["-J".into(), host.jump_host.trim().to_string()]);
    }
    let session = if taken.is_empty() { fresh } else { taken };
    argv.extend([target, for_far(&far_script(cwd, session, !taken.is_empty()))]);
    let session = if has_tmux == Some(false) { String::new() } else { session.to_string() };
    Ok(Launch { argv, cwd: None, session, remote: true })
}

/// Folders added to PATH, a terminal type and a UTF-8 language: what to set, and what to take away.
fn environment(var: impl Fn(&str) -> Option<String>, home: &Path) -> (Vec<(&'static str, String)>, Vec<&'static str>) {
    let h = home.display();
    let mut path = format!("/opt/homebrew/bin:/usr/local/bin:{h}/.local/bin:{h}/.cargo/bin:{h}/.npm-global/bin");
    if let Some(old) = var("PATH").filter(|p| !p.is_empty()) {
        path = format!("{path}:{old}");
    }
    let utf8 = |v: &str| v.to_ascii_lowercase().replace('-', "").contains("utf8");
    let lang = var("LANG").filter(|v| utf8(v)).unwrap_or_else(|| "en_US.UTF-8".into());
    // tmux refuses to start inside another tmux's environment (L-Lab may have been started from one)
    let mut remove = vec!["TMUX", "TMUX_PANE"];
    remove.extend(["LC_ALL", "LC_CTYPE"].into_iter().filter(|k| var(k).is_some_and(|v| !utf8(&v))));
    (vec![("PATH", path), ("TERM", "xterm-256color".into()), ("LANG", lang)], remove)
}

// ── the open tabs ───────────────────────────────────────

enum In {
    Bytes(Vec<u8>),
    End,
}

struct Screen {
    ring: VecDeque<u8>,
    /// This much of the ring has already reached a browser (which answered any question in it).
    seen: usize,
    /// The start of the ring is gone.
    cut: bool,
    /// `None` = the tab is closed.
    tx: Option<broadcast::Sender<Bytes>>,
}

impl Screen {
    fn push(&mut self, bytes: &[u8]) {
        self.ring.extend(bytes);
        if self.ring.len() > RING {
            let over = self.ring.len() - RING;
            self.ring.drain(..over);
            self.seen = self.seen.saturating_sub(over);
            self.cut = true;
        }
        if self.tx.as_ref().is_some_and(|tx| tx.send(Bytes::copy_from_slice(bytes)).is_ok()) {
            self.seen = self.ring.len();
        }
    }

    fn replay(&mut self) -> Vec<u8> {
        let all: Vec<u8> = self.ring.iter().copied().collect();
        let mut from = 0;
        if self.cut {
            // do not begin in the middle of a line, or at least not of a character
            from = match all.iter().take(4096).position(|&b| b == b'\n') {
                Some(i) => i + 1,
                None => all.iter().take_while(|&&b| b & 0xC0 == 0x80).count(),
            };
        }
        let seen = self.seen.max(from);
        let mut out = strip_queries(&all[from..seen]);
        out.extend_from_slice(&all[seen..]);
        self.seen = all.len();
        out
    }
}

/// Replaying a program's question to the terminal (cursor position, device, colour) would make the new
/// browser answer it again, and the answer lands at the prompt as typed text.
fn strip_queries(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"\x1b[") {
            let body = rest[2..].iter().take_while(|&&c| (0x20..0x40).contains(&c)).count();
            if let Some(&last) = rest.get(2 + body) {
                let inner = &rest[2..2 + body];
                if matches!(last, b'n' | b'c') || (last == b'p' && inner.ends_with(b"$")) || (last == b'q' && inner.starts_with(b">")) {
                    i += 3 + body;
                    continue;
                }
            }
        } else if rest.starts_with(b"\x1b]") {
            let body = rest[2..].iter().take_while(|&&c| c != 0x07 && c != 0x1b).count();
            let end = if rest[2 + body..].starts_with(b"\x07") { 1 } else if rest[2 + body..].starts_with(b"\x1b\\") { 2 } else { 0 };
            if end > 0 && rest[2..2 + body].ends_with(b"?") {
                i += 2 + body + end;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

struct Tab {
    id: String,
    host_id: String,
    title: String,
    remote: bool,
    session: Mutex<String>,
    alive: AtomicBool,
    screen: Mutex<Screen>,
    input: mpsc::Sender<In>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    /// Bytes the terminal has shown so far.
    written: AtomicUsize,
    /// `written` when the far shell said it was starting; 0 = not yet.
    ready: AtomicUsize,
}

impl Tab {
    fn info(&self) -> TermTab {
        TermTab { id: self.id.clone(), host_id: self.host_id.clone(), title: self.title.clone(), session: self.session.lock().unwrap().clone(), alive: self.alive.load(SeqCst) }
    }

    fn open(&self) -> bool {
        self.screen.lock().unwrap().tx.is_some()
    }

    fn running(&self) -> bool {
        self.alive.load(SeqCst) && self.open()
    }

    /// What is on screen, and what comes after it, with nothing lost or twice between the two.
    fn watch(&self) -> (broadcast::Receiver<Bytes>, Vec<u8>) {
        let mut screen = self.screen.lock().unwrap();
        let rx = screen.tx.as_ref().map_or_else(|| broadcast::channel(1).1, |tx| tx.subscribe());
        (rx, screen.replay())
    }

    fn type_bytes(&self, bytes: Vec<u8>) {
        // fails only when the process is gone, which the tab already shows
        let _ = self.input.send(In::Bytes(bytes));
    }

    fn resize(&self, cols: u16, rows: u16) {
        let _ = self.master.lock().unwrap().resize(size(cols, rows));
    }

    /// Of one chunk from the PTY; `tail` keeps the end of the last one, so a marker cut in two is found.
    fn output(&self, bytes: &[u8], tail: &mut Vec<u8>) {
        self.screen.lock().unwrap().push(bytes);
        let written = self.written.fetch_add(bytes.len(), SeqCst) + bytes.len();
        // only before the far shell starts: nothing typed or printed later can clear the session
        if self.remote && self.ready.load(SeqCst) == 0 {
            tail.extend_from_slice(bytes);
            let has = |mark: &[u8]| tail.windows(mark.len()).any(|w| w == mark);
            if has(NO_TMUX) {
                self.session.lock().unwrap().clear();
            }
            if has(READY) {
                self.ready.store(written, SeqCst);
            }
            tail.drain(..tail.len().saturating_sub(NO_TMUX.len()));
        }
    }

    /// A line of L-Lab's own on the screen.
    fn note(&self, line: &str) {
        self.screen.lock().unwrap().push(format!("\r\n[L-Lab] {line}\r\n").as_bytes());
    }

    /// Close the PTY and end this tab's own process, never its group: a tmux server lives on.
    fn shut(&self) {
        self.screen.lock().unwrap().tx = None;
        let mut child = self.child.lock().unwrap();
        // checked first: a reaped process id may already be someone else's
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    let or = |v: u16, d: u16| if v == 0 { d } else { v.clamp(2, 500) };
    PtySize { cols: or(cols, 80), rows: or(rows, 24), pixel_width: 0, pixel_height: 0 }
}

/// The open terminals of this server.
#[derive(Default)]
pub struct Terms {
    tabs: Mutex<Vec<Arc<Tab>>>,
}

impl Drop for Terms {
    fn drop(&mut self) {
        for tab in self.tabs.get_mut().map(std::mem::take).unwrap_or_default() {
            tab.shut();
        }
    }
}

const FULL: &str = "已經開了 20 個終端機，請先關掉一個";

impl Terms {
    fn full(&self) -> bool {
        self.tabs.lock().unwrap().len() >= MAX_TABS
    }

    fn get(&self, id: &str) -> Option<Arc<Tab>> {
        self.tabs.lock().unwrap().iter().find(|t| t.id == id).cloned()
    }

    fn list(&self) -> Vec<TermTab> {
        self.tabs.lock().unwrap().iter().map(|t| t.info()).collect()
    }

    fn close(&self, id: &str) -> bool {
        let tab = {
            let mut tabs = self.tabs.lock().unwrap();
            tabs.iter().position(|t| t.id == id).map(|i| tabs.remove(i))
        };
        tab.map(|t| t.shut()).is_some()
    }

    fn spawn(&self, launch: Launch, host_id: &str, title: String, cols: u16, rows: u16) -> Result<Arc<Tab>, String> {
        let mut tabs = self.tabs.lock().unwrap();
        if tabs.len() >= MAX_TABS {
            return Err(FULL.into());
        }
        let fail = |e: String| {
            let why: String = e.chars().filter(|c| !c.is_control()).take(120).collect();
            format!("終端機開不起來（{why}），請再試一次")
        };
        let pair = native_pty_system().openpty(size(cols, rows)).map_err(|e| fail(e.to_string()))?;
        let mut cmd = CommandBuilder::from_argv(launch.argv.iter().map(Into::into).collect());
        let (set, remove) = environment(|k| std::env::var(k).ok(), &dirs::home_dir().unwrap_or_else(|| "/tmp".into()));
        for key in remove {
            cmd.env_remove(key);
        }
        for (key, value) in set {
            cmd.env(key, value);
        }
        if let Some(dir) = &launch.cwd {
            cmd.cwd(dir);
        }
        let mut reader = pair.master.try_clone_reader().map_err(|e| fail(e.to_string()))?;
        let mut writer = pair.master.take_writer().map_err(|e| fail(e.to_string()))?;
        let child = pair.slave.spawn_command(cmd).map_err(|e| fail(e.to_string()))?;
        drop(pair.slave);
        let (input, typed) = mpsc::channel();
        let tab = Arc::new(Tab {
            id: format!("tm_{}", random_hex()),
            host_id: host_id.to_string(),
            title,
            remote: launch.remote,
            session: Mutex::new(launch.session),
            alive: AtomicBool::new(true),
            screen: Mutex::new(Screen { ring: VecDeque::new(), seen: 0, cut: false, tx: Some(broadcast::channel(256).0) }),
            input,
            master: Mutex::new(pair.master),
            child: Mutex::new(child),
            written: AtomicUsize::new(0),
            ready: AtomicUsize::new(0),
        });
        // Dropping the PTY writer types Enter and Ctrl-D: it goes only after the reader saw the end, when
        // nothing holds the other side; earlier, a tmux session would receive them and could end.
        std::thread::spawn(move || {
            while let Ok(In::Bytes(b)) = typed.recv() {
                let _ = writer.write_all(&b);
            }
        });
        let t = tab.clone();
        std::thread::spawn(move || {
            let (mut buf, mut tail) = ([0u8; 8192], Vec::new());
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => t.output(&buf[..n], &mut tail),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = t.input.send(In::End);
        });
        let t = tab.clone();
        std::thread::spawn(move || {
            // polled: the PTY stays open while a background program holds it, after the shell is gone
            while matches!(t.child.lock().unwrap().try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
            t.alive.store(false, SeqCst);
        });
        tabs.push(tab.clone());
        Ok(tab)
    }
}

/// Type `line` once the shell shows its first output (or after 1.5 s), and has stopped drawing.
fn type_later(tab: Arc<Tab>, line: String) {
    std::thread::spawn(move || {
        let wait = |limit: Duration, done: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !done() && start.elapsed() < limit && tab.running() {
                std::thread::sleep(Duration::from_millis(30));
            }
            done()
        };
        // over SSH the first output may be a password question, which must never receive the command
        if tab.remote && !wait(Duration::from_secs(600), &|| tab.ready.load(SeqCst) > 0) {
            tab.note(&format!("還沒連上，指令沒有打；連上後請自己輸入：{line}"));
            return;
        }
        let from = tab.ready.load(SeqCst);
        wait(Duration::from_millis(1500), &|| tab.written.load(SeqCst) > from);
        let (start, mut quiet, mut last) = (Instant::now(), Instant::now(), tab.written.load(SeqCst));
        while quiet.elapsed() < Duration::from_millis(300) && start.elapsed() < Duration::from_secs(3) && tab.running() {
            std::thread::sleep(Duration::from_millis(30));
            let now = tab.written.load(SeqCst);
            if now != last {
                (quiet, last) = (Instant::now(), now);
            }
        }
        if tab.running() {
            tab.type_bytes(format!("{line}\n").into_bytes());
        } else {
            tab.note(&format!("終端機已結束，指令沒有打：{line}"));
        }
    });
}

// ── asking a host about tmux ────────────────────────────

/// `Err` = the host could not be asked (ssh's own failure is 255).
async fn ask(s: &AppState, host: &HostConfig, script: &str) -> Result<(i32, String, String), ()> {
    let script = format!("{FAR_PATH}{script}");
    let command = if host.kind == HostKind::LocalMac { script } else { for_far(&script) };
    match s.hosts_backend.exec_command(host, None, &command).await {
        Ok((code, out, err)) if code != 255 => Ok((code, out, err)),
        _ => Err(()),
    }
}

const PROBE: &str = "command -v tmux >/dev/null 2>&1 && echo yes || echo no";
const LIST: &str = "command -v tmux >/dev/null 2>&1 || exit 0; tmux -u list-sessions -F '#{session_name}'";

fn kill_script(session: &str) -> String {
    format!("tmux kill-session -t {}", shell_quote(&format!("={session}")))
}

/// tmux's ways of saying there is nothing there.
fn none_there(err: &str) -> bool {
    err.contains("no server running") || err.contains("can't find session") || (err.contains("error connecting to") && err.contains("No such file"))
}

fn first_line(err: &str) -> String {
    err.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).take(80).collect()
}

fn listed(name: &str, answer: Result<(i32, String, String), ()>) -> Result<Vec<String>, String> {
    match answer {
        Err(()) => Err(format!("問不到「{name}」的工作階段，請確認連線後再試")),
        Ok((0, out, _)) => Ok(out.lines().filter(|l| valid_session(l)).take(200).map(String::from).collect()),
        Ok((_, _, err)) if none_there(&err) => Ok(Vec::new()),
        Ok((_, _, err)) => Err(format!("「{name}」的 tmux 回報錯誤：{}，請在終端機裡檢查", first_line(&err))),
    }
}

fn ended(answer: Result<(i32, String, String), ()>) -> Result<(), String> {
    match answer {
        Err(()) => Err("問不到主機，工作階段還在；請在終端機裡輸入 exit，或只關分頁".into()),
        Ok((0, ..)) => Ok(()),
        Ok((_, _, err)) if none_there(&err) => Ok(()),
        Ok((_, _, err)) => Err(format!("工作階段結束不了（{}），請在終端機裡輸入 exit", first_line(&err))),
    }
}

// ── routes ──────────────────────────────────────────────

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/terms", get(list).post(open))
        .route("/api/terms/sessions", get(sessions))
        .route("/api/terms/{id}", delete(close))
        .route("/api/terms/{id}/ws", get(socket))
}

fn gone() -> ApiError {
    ApiError::not_found("這個終端機已經關了，請重新整理")
}

async fn list(State(s): State<Shared>) -> Json<Vec<TermTab>> {
    Json(s.terms.list())
}

async fn sessions(State(s): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Res<Vec<String>> {
    let host = find_host(&s, q.get("host_id").map_or("", String::as_str))?;
    if s.mock_mode {
        return Ok(Json(s.hosts_backend.probe_metrics(&host).await.active_tmux));
    }
    listed(&host.name, ask(&s, &host, LIST).await).map(Json).map_err(ApiError::bad)
}

async fn open(State(s): State<Shared>, Json(req): Json<TermOpen>) -> Res<TermTab> {
    if s.terms.full() {
        return Err(ApiError::bad(FULL));
    }
    let host = find_host(&s, &req.host_id)?;
    let taken = req.session.as_str();
    if !taken.is_empty() && !valid_session(taken) {
        return Err(ApiError::bad("工作階段名稱不能用，請從清單裡選"));
    }
    let home = dirs::home_dir().unwrap_or_else(|| "/tmp".into());
    let launch = if s.mock_mode {
        // never a real shell or ssh on synthetic data
        Ok(Launch { argv: vec!["/bin/cat".into()], cwd: None, session: taken.to_string(), remote: false })
    } else if host.kind == HostKind::LocalMac {
        let (set, _) = environment(|k| std::env::var(k).ok(), &home);
        let has_tmux = std::env::split_paths(&set[0].1).any(|d| d.join("tmux").is_file());
        let shell = std::env::var("SHELL").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
        local_launch(&shell, has_tmux, &req.cwd, taken, &fresh_session(), &home)
    } else {
        let has_tmux = match ask(&s, &host, PROBE).await {
            Ok((0, out, _)) => match out.lines().last().map(str::trim) {
                Some("yes") => Some(true),
                Some("no") => Some(false),
                _ => None,
            },
            _ => None,
        };
        let gate = lb_ssh::mux::for_host(&host);
        let open = gate.is_open(&host).await;
        if !open {
            // it connects by itself, to ask for a password, and counts like every other connection
            gate.count().map_err(ApiError::bad)?;
        }
        remote_launch(&host, &req.cwd, taken, &fresh_session(), has_tmux, &home).map(|mut l| {
            if let Some(shared) = lb_ssh::mux::use_args(&host).filter(|_| open) {
                let last = l.argv.split_off(l.argv.len() - 2);
                l.argv = ["ssh", "-tt"].map(String::from).into_iter().chain(shared).chain(last).collect();
            }
            l
        })
    }
    .map_err(ApiError::bad)?;
    let place = if taken.is_empty() { req.cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("") } else { taken };
    let title = if place.is_empty() { host.name.clone() } else { format!("{} · {place}", host.name) };
    let tab = s.terms.spawn(launch, &host.id, title, req.cols, req.rows).map_err(ApiError::bad)?;
    if !req.run.trim().is_empty() {
        type_later(tab.clone(), req.run.clone());
    }
    Ok(Json(tab.info()))
}

async fn close(State(s): State<Shared>, AxPath(id): AxPath<String>, Query(q): Query<HashMap<String, String>>) -> Res<Value> {
    let tab = s.terms.get(&id).ok_or_else(gone)?;
    let session = tab.session.lock().unwrap().clone();
    if q.get("end").is_some_and(|v| v == "1") && !session.is_empty() && !s.mock_mode {
        let host = find_host(&s, &tab.host_id)?;
        // the tab stays when this fails, so the session is not forgotten
        ended(ask(&s, &host, &kill_script(&session)).await).map_err(ApiError::bad)?;
    }
    // ending the process can take a moment
    let _ = tokio::task::spawn_blocking(move || s.terms.close(&id)).await;
    Ok(Json(json!({ "ok": true })))
}

async fn socket(State(s): State<Shared>, AxPath(id): AxPath<String>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    // a page always sends Origin on a WebSocket (and `cors` judges it); without one, a shell is not handed out
    if !headers.contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "請從 L-Lab 的畫面開終端機" }))).into_response();
    }
    match s.terms.get(&id) {
        Some(tab) => upgrade.on_upgrade(move |ws| attach(ws, tab)),
        None => gone().into_response(),
    }
}

/// The next bytes for one browser; `None` = the tab was closed. One that fell behind starts over from
/// the ring (after a terminal reset), so it never holds the PTY or the other browsers back.
async fn next_output(tab: &Tab, rx: &mut broadcast::Receiver<Bytes>) -> Option<Bytes> {
    match rx.recv().await {
        Ok(bytes) => Some(bytes),
        Err(RecvError::Closed) => None,
        Err(RecvError::Lagged(_)) => {
            let (again, screen) = tab.watch();
            *rx = again;
            Some([b"\x1bc".as_slice(), &screen].concat().into())
        }
    }
}

async fn attach(mut ws: WebSocket, tab: Arc<Tab>) {
    let (mut rx, screen) = tab.watch();
    if !screen.is_empty() && ws.send(Message::Binary(screen.into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            out = next_output(&tab, &mut rx) => match out {
                Some(bytes) => if ws.send(Message::Binary(bytes)).await.is_err() { return },
                None => break,
            },
            got = ws.recv() => match got {
                Some(Ok(Message::Binary(bytes))) => tab.type_bytes(bytes.into()),
                Some(Ok(Message::Text(text))) => {
                    let v: Value = serde_json::from_str(&text).unwrap_or_default();
                    if let (Some(cols), Some(rows)) = (v["cols"].as_u64(), v["rows"].as_u64()) {
                        let bound = |n: u64| n.clamp(2, 500) as u16;
                        tab.resize(bound(cols), bound(rows));
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
        }
    }
    let _ = ws.send(Message::Close(None)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use futures_util::{SinkExt, StreamExt};
    use http_body_util::BodyExt;
    use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest};
    use tower::ServiceExt;

    fn host(kind: HostKind) -> HostConfig {
        HostConfig { id: "h".into(), name: "測試主機".into(), kind, address: "host.invalid".into(), port: 22, user: "ellrin".into(), ssh_key_path: String::new(), jump_host: String::new(), work_root: String::new(), note: String::new() }
    }

    /// `/bin/sh` that writes no history into the real home.
    fn sh(extra: &[&str]) -> Launch {
        let argv = ["/usr/bin/env", "HISTFILE=/dev/null", "ENV=/dev/null", "/bin/sh"].iter().chain(extra).map(|s| s.to_string()).collect();
        Launch { argv, cwd: None, session: String::new(), remote: false }
    }

    fn spawn(terms: &Terms, launch: Launch) -> Arc<Tab> {
        terms.spawn(launch, "mac-local", "t".into(), 80, 24).unwrap()
    }

    fn screen(tab: &Tab) -> String {
        String::from_utf8_lossy(&tab.screen.lock().unwrap().ring.iter().copied().collect::<Vec<_>>()).into_owned()
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn gone_process(pid: u32) -> bool {
        !std::process::Command::new("/bin/kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().unwrap().success()
    }

    fn pid(tab: &Tab) -> u32 {
        tab.child.lock().unwrap().process_id().unwrap()
    }

    // ── step 1 ──

    #[test]
    fn local_commands() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join("work dir")).unwrap();
        let with = local_launch("/bin/zsh", true, "~/work dir", "", "lore_ab12cd34", home.path()).unwrap();
        assert_eq!(with.argv[..5], ["tmux", "new-session", "-A", "-s", "lore_ab12cd34"]);
        assert_eq!(with.argv[5..], OWN_LOOK);
        assert_eq!((with.session.as_str(), with.cwd, with.remote), ("lore_ab12cd34", Some(home.path().join("work dir")), false));
        assert_eq!(local_launch("/bin/zsh", true, "", "eval-prep", "lore_x", home.path()).unwrap().argv[4..], ["eval-prep"]);
        let without = local_launch("/bin/zsh", false, "", "", "lore_x", home.path()).unwrap();
        assert_eq!((without.argv, without.session, without.cwd), (vec!["/bin/zsh".to_string(), "-l".into()], String::new(), None));
        assert!(local_launch("/bin/zsh", false, "", "eval-prep", "lore_x", home.path()).unwrap_err().contains("tmux"));
        assert!(local_launch("/bin/zsh", true, "no/such", "", "lore_x", home.path()).unwrap_err().contains("no/such"));
    }

    #[test]
    fn remote_commands() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join(".ssh")).unwrap();
        std::fs::write(home.path().join(".ssh/k"), "").unwrap();
        let mut h = host(HostKind::GpuServer);
        let plain = remote_launch(&h, "", "", "lore_a", Some(true), home.path()).unwrap();
        let shared = lb_ssh::mux::open_args(&h);
        assert_eq!(plain.argv[..6], ["ssh", "-tt", "-o", "ConnectTimeout=6", "-o", "StrictHostKeyChecking=accept-new"]);
        assert_eq!(plain.argv[6..6 + shared.len()], shared);
        assert_eq!(plain.argv[6 + shared.len()..], ["ellrin@host.invalid", &for_far(&far_script("", "lore_a", false))]);
        assert_eq!((plain.session.as_str(), plain.cwd, plain.remote), ("lore_a", None, true));
        (h.port, h.ssh_key_path, h.jump_host, h.user) = (2222, "~/.ssh/k".into(), " jump.invalid ".into(), String::new());
        let full = remote_launch(&h, "~/p", "eval-prep", "lore_a", Some(false), home.path()).unwrap();
        let key = home.path().join(".ssh/k").to_string_lossy().into_owned();
        assert_eq!(full.argv[6 + shared.len()..], ["-p", "2222", "-i", &key, "-J", "jump.invalid", "host.invalid", &for_far(&far_script("~/p", "eval-prep", true))]);
        assert_eq!(full.session, "", "no tmux there: it ends with the tab");
        assert!(!full.argv.iter().any(|a| a.contains("BatchMode")));
        h.ssh_key_path = "~/.ssh/absent".into();
        assert!(!remote_launch(&h, "", "", "lore_a", None, home.path()).unwrap().argv.contains(&"-i".to_string()));
        h.address = "-oProxyCommand=x".into();
        assert!(remote_launch(&h, "", "", "lore_a", None, home.path()).is_err());
        h.address = " ".into();
        assert!(remote_launch(&h, "", "", "lore_a", None, home.path()).is_err());
    }

    /// The far command is run here by `/bin/sh` with a PATH that holds only fakes: no real tmux or shell.
    #[test]
    fn far_command_survives_hostile_names() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let evil = tmp.path().join("a'; touch pwned; $(touch pwned2) `x` \"b");
        std::fs::create_dir(&evil).unwrap();
        std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).unwrap();
        let fake = |name: &str| {
            std::fs::write(bin.join(name), "#!/bin/sh\nprintf '<%s>' \"$PWD\" \"$@\"\n").unwrap();
            std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let run = |cwd: &str, session: &str, taken: bool| {
            let script = far_script(cwd, session, taken).replacen(FAR_PATH, "", 1);
            let out = std::process::Command::new("/bin/sh").args(["-c", &for_far(&script)]).current_dir(tmp.path()).env_clear().env("PATH", &bin).env("SHELL", bin.join("login")).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        };
        let session = "s'; touch pwned3; '$(x)";
        assert!(valid_session(session));
        fake("tmux");
        let dir = evil.canonicalize().unwrap().to_string_lossy().into_owned();
        assert!(run(&dir, session, false).ends_with("<;><set><status><off><;><set><mouse><on>"));
        let out = run(&dir, session, true);
        assert_eq!(out, format!("\x1b]7770;ready\x07<{dir}><new-session><-A><-s><{session}>"));
        std::fs::remove_file(bin.join("tmux")).unwrap();
        fake("login");
        let out = run("/no/such/dir", session, true);
        assert!(out.contains("進不去指定的資料夾") && out.contains("\x1b]7770;no-tmux\x07") && out.contains("接不回") && out.ends_with("<-l>"), "{out}");
        for f in ["pwned", "pwned2", "pwned3"] {
            assert!(!tmp.path().join(f).exists() && !evil.join(f).exists(), "{f}");
        }
    }

    #[test]
    fn session_names() {
        for ok in ["lore_0a1b2c3d", "eval-prep", "訓練 一", "a'b"] {
            assert!(valid_session(ok), "{ok}");
        }
        for bad in ["", "#(rm -rf x)", "a:b", "a.b", "-x", "=x", "a\nb", "a\x1b[0m", &"a".repeat(65)] {
            assert!(!valid_session(bad), "{bad:?}");
        }
        let (a, b) = (fresh_session(), fresh_session());
        assert!(valid_session(&a) && a.starts_with("lore_") && a.len() == 13 && a != b, "{a} {b}");
    }

    #[test]
    fn terminal_environment() {
        let vars = |k: &str| [("PATH", "/usr/bin"), ("LANG", "C"), ("LC_ALL", "C"), ("LC_CTYPE", "UTF-8")].iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let (set, remove) = environment(vars, Path::new("/h"));
        assert_eq!(set[0], ("PATH", "/opt/homebrew/bin:/usr/local/bin:/h/.local/bin:/h/.cargo/bin:/h/.npm-global/bin:/usr/bin".to_string()));
        assert_eq!(set[1..], [("TERM", "xterm-256color".to_string()), ("LANG", "en_US.UTF-8".to_string())]);
        assert_eq!(remove, ["TMUX", "TMUX_PANE", "LC_ALL"]);
        assert_eq!(environment(|_| Some("zh_TW.UTF-8".into()), Path::new("/h")).0[2].1, "zh_TW.UTF-8");
    }

    // ── step 2 ──

    #[test]
    fn a_shell_runs_and_stays_listed_after_it_ends() {
        let terms = Terms::default();
        let tab = spawn(&terms, sh(&[]));
        assert!(tab.info().alive);
        tab.type_bytes(b"echo h''i-$TERM\n".to_vec());
        until("output", || screen(&tab).contains("hi-xterm-256color"));
        tab.type_bytes(b"exit\n".to_vec());
        until("exit", || !tab.info().alive);
        assert_eq!(terms.list().len(), 1);
        assert!(terms.close(&tab.id) && !terms.close(&tab.id) && terms.list().is_empty());
    }

    #[test]
    fn at_most_twenty_tabs() {
        let terms = Terms::default();
        let cat = Launch { argv: vec!["/bin/cat".into()], cwd: None, session: String::new(), remote: false };
        let tabs: Vec<_> = (0..20).map(|_| spawn(&terms, cat.clone())).collect();
        assert_eq!(terms.spawn(cat.clone(), "h", "t".into(), 80, 24).err().unwrap(), FULL);
        assert!(terms.full() && terms.close(&tabs[0].id));
        spawn(&terms, cat);
    }

    #[tokio::test]
    async fn a_slow_reader_starts_over_and_holds_nobody_back() {
        let terms = Terms::default();
        let tab = spawn(&terms, sh(&[]));
        let (mut slow, _) = tab.watch();
        let (mut quick, _) = tab.watch();
        let reading = tokio::spawn({
            let tab = tab.clone();
            async move {
                let mut all = Vec::new();
                while !String::from_utf8_lossy(&all).contains("all-done") {
                    all.extend_from_slice(&next_output(&tab, &mut quick).await.unwrap());
                }
                all.len()
            }
        });
        // far more chunks than the channel holds
        tab.type_bytes(b"i=0; while [ $i -lt 40000 ]; do echo line-$i; i=$((i+1)); done; echo all-''done\n".to_vec());
        let got = tokio::time::timeout(Duration::from_secs(20), reading).await.unwrap().unwrap();
        assert!(got > RING, "{got}");
        until("kept", || tab.screen.lock().unwrap().cut);
        let again = next_output(&tab, &mut slow).await.unwrap();
        assert!(again.starts_with(b"\x1bc") && again.len() <= RING + 2 && String::from_utf8_lossy(&again).contains("all-done"));
        assert!(again[2..].starts_with(b"line-"), "begins at a whole line");
    }

    #[test]
    fn a_replay_asks_nothing_twice() {
        let asks = b"a\x1b[6n\x1b[c\x1b[>c\x1b[>q\x1b[?2004$p\x1b]11;?\x07\x1b]10;?\x1b\\b\x1b[31mc\x1b]0;title\x07\x1b[?1049h";
        assert_eq!(strip_queries(asks), b"ab\x1b[31mc\x1b]0;title\x07\x1b[?1049h");
        let mut s = Screen { ring: VecDeque::new(), seen: 0, cut: false, tx: Some(broadcast::channel(8).0) };
        s.push(b"x\x1b[6n");
        assert_eq!(s.replay(), b"x\x1b[6n", "nobody saw it yet: the first browser answers it");
        assert_eq!(s.replay(), b"x");
    }

    // ── step 3 ──

    fn app(mock: bool) -> (tempfile::TempDir, Shared) {
        let dir = tempfile::tempdir().unwrap();
        let (data, local, web) = (dir.path().join("data"), dir.path().join("local"), dir.path().join("web"));
        let s = if mock {
            crate::mock_state(None, data, local, web, None).unwrap()
        } else {
            // live routes, with a host backend that only pretends
            let mut s = Arc::into_inner(crate::mock_state(None, data, local, web, None).unwrap()).unwrap();
            s.mock_mode = false;
            Arc::new(s)
        };
        (dir, s)
    }

    type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    async fn serve(s: &Shared) -> std::net::SocketAddr {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = crate::router(s.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        addr
    }

    async fn connect(addr: std::net::SocketAddr, id: &str, origin: Option<&str>) -> Result<Ws, u16> {
        let mut req = format!("ws://{addr}/api/terms/{id}/ws").into_client_request().unwrap();
        if let Some(o) = origin {
            req.headers_mut().insert("origin", o.parse().unwrap());
        }
        match tokio_tungstenite::connect_async(req).await {
            Ok((ws, _)) => Ok(ws),
            Err(tungstenite::Error::Http(r)) => Err(r.status().as_u16()),
            Err(e) => panic!("{e}"),
        }
    }

    async fn read_until(ws: &mut Ws, want: &str) -> String {
        let mut all = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), async {
            while !String::from_utf8_lossy(&all).contains(want) {
                match ws.next().await.unwrap().unwrap() {
                    tungstenite::Message::Binary(b) => all.extend_from_slice(&b),
                    other => panic!("{other:?}"),
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no {want} in {}", String::from_utf8_lossy(&all)));
        String::from_utf8_lossy(&all).into_owned()
    }

    async fn typed(ws: &mut Ws, line: &str) {
        ws.send(tungstenite::Message::Binary(line.as_bytes().to_vec().into())).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_browser_types_resizes_and_comes_back() {
        let (_dir, s) = app(true);
        let tab = spawn(&s.terms, sh(&[]));
        let addr = serve(&s).await;
        let own = format!("http://{addr}");
        let own = Some(own.as_str());
        let mut one = connect(addr, &tab.id, own).await.unwrap();
        let mut two = connect(addr, &tab.id, own).await.unwrap();
        typed(&mut one, "echo h''i\n").await;
        read_until(&mut one, "\nhi").await;
        read_until(&mut two, "\nhi").await;
        one.send(tungstenite::Message::Text(r#"{"cols":101,"rows":33}"#.into())).await.unwrap();
        typed(&mut one, "stty size\n").await;
        read_until(&mut one, "33 101").await;
        one.send(tungstenite::Message::Text(r#"{"cols":100000,"rows":0}"#.into())).await.unwrap();
        typed(&mut one, "stty size\n").await;
        read_until(&mut one, "2 500").await;
        drop(one);
        drop(two);
        let mut back = connect(addr, &tab.id, own).await.unwrap();
        read_until(&mut back, "33 101").await;
        assert!(s.terms.list()[0].alive);
        typed(&mut back, "exit\n").await;
        until("exit", || !s.terms.list()[0].alive);
        // closing the tab closes the socket
        assert!(s.terms.close(&tab.id));
        let end = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(Ok(m)) = back.next().await {
                if m.is_close() {
                    return true;
                }
            }
            false
        });
        assert!(end.await.unwrap());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_website_gets_no_shell() {
        let (_dir, s) = app(true);
        let tab = spawn(&s.terms, sh(&[]));
        let addr = serve(&s).await;
        for foreign in ["https://example.com", "null", "http://127.0.0.1:7920", "http://127.0.0.1.example.com"] {
            assert_eq!(connect(addr, &tab.id, Some(foreign)).await.err(), Some(403), "{foreign}");
        }
        assert_eq!(connect(addr, &tab.id, None).await.err(), Some(403));
        assert_eq!(connect(addr, "tm_none", Some(&format!("http://{addr}"))).await.err(), Some(404));
    }

    // ── step 4 ──

    #[test]
    fn the_command_is_typed_once_the_shell_shows_something() {
        let terms = Terms::default();
        let tab = spawn(&terms, sh(&[]));
        type_later(tab.clone(), "echo ran-$((6*7))".into());
        until("run", || screen(&tab).contains("ran-42"));
        // a shell that shows nothing still gets it, after 1.5 s
        let silent = spawn(&terms, sh(&["-c", "stty -echo; read x; echo got-$x"]));
        type_later(silent.clone(), "quiet".into());
        until("silent", || screen(&silent).contains("got-quiet"));
    }

    #[test]
    fn over_ssh_the_command_waits_for_the_far_shell() {
        let terms = Terms::default();
        // a stand-in for ssh: a password question, then the far script's two marks in pieces
        let far = "printf 'password: '; stty -echo; read pw; printf '[%s]\\n' \"$pw\"; printf '\\033]7770;no-'; sleep 0.2; printf 'tmux\\007\\033]7770;rea'; sleep 0.2; printf 'dy\\007$ '; read x; echo got-$x; printf '\\033]7770;no-tmux\\007'; read y";
        let mut launch = sh(&["-c", far]);
        (launch.remote, launch.session) = (true, "lore_a".into());
        let tab = spawn(&terms, launch);
        type_later(tab.clone(), "signin".into());
        until("question", || screen(&tab).contains("password:"));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(!screen(&tab).contains("[signin]") && tab.info().session == "lore_a", "{}", screen(&tab));
        tab.type_bytes(b"secret\n".to_vec());
        until("typed", || screen(&tab).contains("got-signin"));
        assert!(screen(&tab).contains("[secret]"));
        assert_eq!(tab.info().session, "", "no tmux there");
        // the connection ends before the far shell: it says so instead of typing
        let mut launch = sh(&["-c", "echo refused"]);
        launch.remote = true;
        let failed = spawn(&terms, launch);
        type_later(failed.clone(), "signin".into());
        until("note", || screen(&failed).contains("指令沒有打"));
    }

    // ── step 5 ──

    async fn req(s: &Shared, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let b = Request::builder().method(method).uri(uri).header("content-type", "application/json");
        let req = b.body(body.map_or_else(Body::empty, |v| Body::from(v.to_string()))).unwrap();
        let res = crate::router(s.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closing_ends_only_the_tabs_own_process() {
        let (_dir, s) = app(true);
        // stands for what lives on, like a tmux server: it takes no hang-up from this terminal
        let mut launch = sh(&["-c", "(trap '' HUP; echo trapped; exec sleep 30 </dev/null >/dev/null 2>&1) & echo other-$!; read x"]);
        launch.session = "lore_a".into();
        let tab = spawn(&s.terms, launch);
        until("other", || screen(&tab).contains("trapped") && screen(&tab).split("other-").nth(1).is_some_and(|t| t.contains('\n')));
        let other: u32 = screen(&tab).split("other-").nth(1).unwrap().lines().next().unwrap().parse().unwrap();
        let own = pid(&tab);
        let (status, _) = req(&s, "DELETE", &format!("/api/terms/{}", tab.id), None).await;
        assert_eq!(status, StatusCode::OK);
        until("child", || gone_process(own));
        assert!(!gone_process(other), "only its own child");
        std::process::Command::new("/bin/kill").arg(other.to_string()).status().unwrap();
        assert_eq!(req(&s, "DELETE", &format!("/api/terms/{}", tab.id), None).await.0, StatusCode::NOT_FOUND);
    }

    #[test]
    fn dropping_the_server_ends_its_own_processes() {
        let terms = Terms::default();
        let tab = spawn(&terms, sh(&[]));
        let own = pid(&tab);
        drop(terms);
        until("child", || gone_process(own));
        assert!(!tab.running());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ending_the_session_too() {
        let (_dir, s) = app(false);
        let mut launch = sh(&["-c", "read x"]);
        launch.session = "lore_a".into();
        let tab = spawn(&s.terms, launch);
        let (status, _) = req(&s, "DELETE", &format!("/api/terms/{}?end=1", tab.id), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(s.terms.list().is_empty());
        assert_eq!(kill_script("eval prep"), "tmux kill-session -t '=eval prep'");
        let said = |code, err: &str| Ok((code, String::new(), err.to_string()));
        assert!(ended(said(0, "")).is_ok());
        assert!(ended(said(1, "can't find session: =x")).is_ok());
        assert!(ended(said(1, "no server running on /tmp/x")).is_ok());
        assert!(ended(Err(())).unwrap_err().contains("還在"));
        assert!(ended(said(127, "sh: tmux: not found")).unwrap_err().contains("not found"));
    }

    #[test]
    fn what_a_host_says_about_its_sessions() {
        let out = |code, out: &str, err: &str| Ok((code, out.to_string(), err.to_string()));
        assert_eq!(listed("h", out(0, "eval-prep\nlore_a\n#(x)\n\n", "")).unwrap(), ["eval-prep", "lore_a"]);
        assert!(listed("h", out(1, "", "error connecting to /tmp/x (No such file or directory)")).unwrap().is_empty());
        assert!(listed("h", out(1, "", "error connecting to /tmp/x (Permission denied)")).unwrap_err().contains("tmux"));
        assert!(listed("h", Err(())).unwrap_err().contains("問不到"));
    }

    // ── step 6 ──

    #[tokio::test(flavor = "multi_thread")]
    async fn mock_tabs_only_echo() {
        let (_dir, s) = app(true);
        let (status, tab) = req(&s, "POST", "/api/terms", Some(json!({ "host_id": "gpu-01", "cwd": "/workspace/seg", "run": "typed-back" }))).await;
        assert_eq!(status, StatusCode::OK, "{tab}");
        let tab: TermTab = serde_json::from_value(tab).unwrap();
        assert!(tab.alive && tab.session.is_empty() && tab.title.ends_with(" · seg"), "{tab:?}");
        let live = s.terms.get(&tab.id).unwrap();
        assert!(!live.remote);
        until("echo", || screen(&live).contains("typed-back"));
        assert_eq!(req(&s, "GET", "/api/terms", None).await.1.as_array().unwrap().len(), 1);
        let (status, names) = req(&s, "GET", "/api/terms/sessions?host_id=gpu-01", None).await;
        assert_eq!((status, names), (StatusCode::OK, json!(["eval-prep", "tensorboard"])));
        assert_eq!(req(&s, "POST", "/api/terms", Some(json!({ "host_id": "nope" }))).await.0, StatusCode::NOT_FOUND);
        let (status, err) = req(&s, "POST", "/api/terms", Some(json!({ "host_id": "gpu-01", "session": "#(x)" }))).await;
        assert!(status == StatusCode::BAD_REQUEST && err["error"].as_str().unwrap().contains("名稱"));
    }
}
