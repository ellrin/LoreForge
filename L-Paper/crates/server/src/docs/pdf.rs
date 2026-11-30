//! Package S6b (docs/word-mode.md §7): a PDF beside the Word file, printed by headless Chrome
//! from ui/docx/print.html. The route's logic is `make_pdf`, which takes a `&dyn Chrome` so
//! tests use a fake.
//!
//! `RealChrome` drives one Chrome over its DevTools pipe (`--remote-debugging-pipe`: JSON
//! messages ended by NUL on fds 3 and 4, no websocket needed): it loads the print page once,
//! waits in real time until the page says `data-ready="1"` (the document is in, every page laid
//! out), and prints that same load with the page size the document sets (`Page.printToPDF`,
//! `preferCSSPageSize`). Printing a second load with `--print-to-pdf` raced the document
//! (measured 2026-12-01: a 29-page file was never ready under `--virtual-time-budget`).

use super::*;
use std::path::Path as FsPath;
use std::time::Duration;

/// How long one Chrome run may take (loading, laying out, printing) before its whole process group is killed.
const LIMIT: Duration = Duration::from_secs(180);

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/docs/{id}/pdf", post(make_pdf_route))
}

/// What the route needs from a browser; tests put a fake in.
pub trait Chrome {
    /// Load `url`, wait until `<html data-ready>` is "1" (then print that load to `out`) or
    /// "error", or `limit` passes.
    fn print_when_ready(&self, url: &str, out: &FsPath, limit: Duration) -> Result<Ready, String>;
}

/// An error answer: status and the JSON body.
pub type Failure = (StatusCode, serde_json::Value);

fn failure(code: StatusCode, msg: impl Into<String>) -> Failure {
    (code, serde_json::json!({ "error": msg.into() }))
}

// ---- arguments (small fns, checked by a test) ----

/// Arguments every run shares (the same set as L-Slide's `run_chrome`). No `--user-data-dir`:
/// headless Chrome then makes and removes its own profile; with one it never prints.
fn base_args() -> Vec<String> {
    ["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", "--disable-background-networking", "--disable-component-update", "--disable-sync", "--use-mock-keychain", "--password-store=basic"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// The page the PDF is printed from.
fn print_url(base: &str, id: &str) -> String {
    let enc: String = id.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("http://{}/docx/print.html?id={enc}", base.trim_end_matches('/'))
}

// ---- the page's state ----

#[derive(Debug, PartialEq)]
pub enum Ready {
    Yes,
    Error(String),
    No,
}

// ---- the route's logic ----

/// `<stem>.pdf` beside the Word file.
fn pdf_path(docx: &FsPath) -> PathBuf {
    docx.with_extension("pdf")
}

/// Print `docx` to the PDF beside it. `base` is this server's `host:port`.
pub fn make_pdf(chrome: &dyn Chrome, id: &str, docx: &FsPath, base: &str, overwrite: bool) -> Result<PathBuf, Failure> {
    let out = pdf_path(docx);
    if out.exists() && !overwrite {
        return Err((StatusCode::CONFLICT, serde_json::json!({ "error": "已經有同名的 PDF", "path": out.display().to_string() })));
    }
    let url = print_url(base, id);
    let stem = docx.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
    let tmp = out.with_file_name(format!(".{stem}.printing-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let state = chrome.print_when_ready(&url, &tmp, LIMIT);
    let fail_tmp = |f: Failure| {
        let _ = std::fs::remove_file(&tmp);
        Err(f)
    };
    match state {
        Ok(Ready::Yes) if tmp.is_file() => {}
        Ok(Ready::Yes) => return fail_tmp(failure(StatusCode::INTERNAL_SERVER_ERROR, "沒有產生 PDF")),
        Ok(Ready::Error(msg)) => return fail_tmp(failure(StatusCode::UNPROCESSABLE_ENTITY, if msg.is_empty() { "文件載入失敗".to_string() } else { msg })),
        Ok(Ready::No) => return fail_tmp(failure(StatusCode::GATEWAY_TIMEOUT, "文件沒有載入完成")),
        Err(e) => return fail_tmp(failure(StatusCode::INTERNAL_SERVER_ERROR, format!("Chrome 失敗：{e}"))),
    }
    if let Err(e) = std::fs::rename(&tmp, &out) {
        let _ = std::fs::remove_file(&tmp);
        return Err(failure(StatusCode::INTERNAL_SERVER_ERROR, format!("無法寫入 PDF：{e}")));
    }
    Ok(out)
}

#[derive(Deserialize, Default)]
struct PdfBody {
    #[serde(default)]
    overwrite: bool,
}

async fn make_pdf_route(AxPath(id): AxPath<String>, headers: axum::http::HeaderMap, body: Option<Json<PdfBody>>) -> axum::response::Response {
    let overwrite = body.map(|b| b.0.overwrite).unwrap_or(false);
    let Some(docx) = path_of(&id) else { return fail(StatusCode::NOT_FOUND, "找不到這份文件") };
    // Chrome loads this server itself: 127.0.0.1 on its own port, never a host the request names
    let _ = &headers;
    let Some(port) = crate::BOUND_PORT.get().copied() else {
        return fail(StatusCode::SERVICE_UNAVAILABLE, "伺服器位址未知");
    };
    let host = format!("127.0.0.1:{port}");
    let Some(bin) = RealChrome::find() else { return fail(StatusCode::SERVICE_UNAVAILABLE, "找不到 Chrome") };
    let res = tokio::task::spawn_blocking(move || make_pdf(&bin, &id, &docx, &host, overwrite)).await;
    match res {
        Ok(Ok(p)) => Json(serde_json::json!({ "path": p.display().to_string() })).into_response(),
        Ok(Err((code, v))) => (code, Json(v)).into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- the real browser ----

pub struct RealChrome(PathBuf);

impl RealChrome {
    /// `CHROME`, else the usual install places.
    pub fn find() -> Option<RealChrome> {
        if let Some(p) = std::env::var_os("CHROME").map(PathBuf::from).filter(|p| p.is_file()) {
            return Some(RealChrome(p));
        }
        [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .map(RealChrome)
    }

}

unsafe extern "C" {
    fn dup2(old: i32, new: i32) -> i32;
}

/// One DevTools conversation over Chrome's pipe: JSON messages ended by NUL.
struct Pipe {
    w: std::io::PipeWriter,
    r: std::io::PipeReader,
    buf: Vec<u8>,
    next: u64,
}

impl Pipe {
    fn call(&mut self, method: &str, params: serde_json::Value, session: Option<&str>) -> Result<serde_json::Value, String> {
        use std::io::{Read, Write};
        self.next += 1;
        let id = self.next;
        let mut msg = serde_json::json!({ "id": id, "method": method, "params": params });
        if let Some(sid) = session {
            msg["sessionId"] = serde_json::Value::String(sid.to_string());
        }
        let mut out = serde_json::to_vec(&msg).map_err(|e| e.to_string())?;
        out.push(0);
        self.w.write_all(&out).map_err(|e| format!("寫入 Chrome 失敗：{e}"))?;
        loop {
            while let Some(end) = self.buf.iter().position(|&b| b == 0) {
                let one: Vec<u8> = self.buf.drain(..=end).collect();
                let v: serde_json::Value = serde_json::from_slice(&one[..one.len() - 1]).map_err(|e| e.to_string())?;
                if v["id"].as_u64() == Some(id) {
                    if let Some(err) = v.get("error") {
                        return Err(format!("{method}: {err}"));
                    }
                    return Ok(v["result"].clone());
                }
            }
            let mut chunk = [0u8; 65536];
            let n = self.r.read(&mut chunk).map_err(|e| format!("讀取 Chrome 失敗：{e}"))?;
            if n == 0 {
                return Err("Chrome 結束了".into());
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

impl Chrome for RealChrome {
    fn print_when_ready(&self, url: &str, out: &FsPath, limit: Duration) -> Result<Ready, String> {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let (to_r, to_w) = std::io::pipe().map_err(|e| e.to_string())?;
        let (from_r, from_w) = std::io::pipe().map_err(|e| e.to_string())?;
        let (rfd, wfd) = (to_r.as_raw_fd(), from_w.as_raw_fd());
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let profile = std::env::temp_dir().join(format!("pc-chrome-{}-{stamp}", std::process::id()));
        let errf = profile.with_extension("err");
        let err_file = std::fs::File::create(&errf).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(&self.0);
        cmd.args(base_args())
            .arg("--remote-debugging-pipe")
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(err_file))
            .process_group(0);
        // SAFETY: only dup2 between fork and exec: the pipe ends become fds 3 and 4, as Chrome expects.
        unsafe {
            cmd.pre_exec(move || {
                if dup2(rfd, 3) < 0 || dup2(wfd, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        drop(to_r);
        drop(from_w);
        // a watchdog: past the limit the whole group goes, and the pipe read ends with EOF
        let pid = child.id();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d2 = done.clone();
        let watchdog = std::thread::spawn(move || {
            let until = std::time::Instant::now() + limit;
            while std::time::Instant::now() < until {
                if d2.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            kill_group_pid(pid);
        });
        let deadline = std::time::Instant::now() + limit;
        let mut pipe = Pipe { w: to_w, r: from_r, buf: Vec::new(), next: 0 };
        let result = (|| -> Result<Ready, String> {
            let target = pipe.call("Target.createTarget", serde_json::json!({ "url": "about:blank" }), None)?;
            let tid = target["targetId"].as_str().ok_or("沒有分頁")?.to_string();
            let att = pipe.call("Target.attachToTarget", serde_json::json!({ "targetId": tid, "flatten": true }), None)?;
            let sid = att["sessionId"].as_str().ok_or("接不上分頁")?.to_string();
            pipe.call("Page.navigate", serde_json::json!({ "url": url }), Some(&sid))?;
            let ready = loop {
                let v = pipe.call(
                    "Runtime.evaluate",
                    serde_json::json!({ "expression": "JSON.stringify([document.documentElement.dataset.ready || '', document.documentElement.dataset.error || ''])", "returnByValue": true }),
                    Some(&sid),
                )?;
                let pair: Vec<String> = v["result"]["value"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
                match pair.first().map(String::as_str) {
                    Some("1") => break Ready::Yes,
                    Some("error") => break Ready::Error(pair.get(1).cloned().unwrap_or_default()),
                    _ if std::time::Instant::now() >= deadline => break Ready::No,
                    _ => std::thread::sleep(Duration::from_millis(250)),
                }
            };
            if ready != Ready::Yes {
                return Ok(ready);
            }
            let pdf = pipe.call(
                "Page.printToPDF",
                serde_json::json!({ "preferCSSPageSize": true, "printBackground": true, "displayHeaderFooter": false, "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0 }),
                Some(&sid),
            )?;
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD.decode(pdf["data"].as_str().ok_or("沒有 PDF 資料")?).map_err(|e| e.to_string())?;
            std::fs::write(out, bytes).map_err(|e| e.to_string())?;
            Ok(Ready::Yes)
        })();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = pipe.call("Browser.close", serde_json::json!({}), None);
        kill_group_pid(pid);
        let _ = child.wait();
        let _ = watchdog.join();
        let _ = std::fs::remove_dir_all(&profile);
        let _ = std::fs::remove_file(&errf);
        result
    }
}

/// The whole process group of `pid` (Chrome's renderers, GPU process, crash handler).
fn kill_group_pid(pid: u32) {
    let _ = std::process::Command::new("/bin/kill").args(["-KILL", "--", &format!("-{pid}")]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A browser whose page ends in `state`; when ready it "prints".
    struct Fake {
        state: Ready,
        calls: Mutex<Vec<String>>,
    }
    impl Fake {
        fn new(state: Ready) -> Fake {
            Fake { state, calls: Mutex::new(vec![]) }
        }
    }
    impl Chrome for Fake {
        fn print_when_ready(&self, url: &str, out: &FsPath, _l: Duration) -> Result<Ready, String> {
            self.calls.lock().unwrap().push(url.to_string());
            if self.state == Ready::Yes {
                std::fs::write(out, b"%PDF-fake").map_err(|e| e.to_string())?;
            }
            Ok(match &self.state {
                Ready::Yes => Ready::Yes,
                Ready::No => Ready::No,
                Ready::Error(m) => Ready::Error(m.clone()),
            })
        }
    }

    fn docx_in(dir: &FsPath) -> PathBuf {
        let p = dir.join("ellrin notes.docx");
        std::fs::write(&p, b"PK").unwrap();
        p
    }

    #[test]
    fn args_and_ready_check() {
        let a = base_args();
        assert!(a.contains(&"--headless=new".to_string()));
        assert_eq!(print_url("127.0.0.1:5173", "a b/1"), "http://127.0.0.1:5173/docx/print.html?id=a%20b%2F1");
        let dir = tempfile::tempdir().unwrap();
        let f = Fake::new(Ready::Yes);
        make_pdf(&f, "a b", &docx_in(dir.path()), "127.0.0.1:9", false).unwrap();
        assert_eq!(f.calls.lock().unwrap().as_slice(), ["http://127.0.0.1:9/docx/print.html?id=a%20b"], "one load, the page on this server");
    }

    #[test]
    fn refuses_when_page_not_ready() {
        let dir = tempfile::tempdir().unwrap();
        let docx = docx_in(dir.path());
        let e = make_pdf(&Fake::new(Ready::No), "d1", &docx, "127.0.0.1:1", false).unwrap_err();
        assert_eq!((e.0, e.1["error"].as_str().unwrap()), (StatusCode::GATEWAY_TIMEOUT, "文件沒有載入完成"));
        let e = make_pdf(&Fake::new(Ready::Error("HTTP 404".into())), "d1", &docx, "127.0.0.1:1", false).unwrap_err();
        assert_eq!((e.0, e.1["error"].as_str().unwrap()), (StatusCode::UNPROCESSABLE_ENTITY, "HTTP 404"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing left beside the file");
        let out = make_pdf(&Fake::new(Ready::Yes), "d1", &docx, "127.0.0.1:1", false).unwrap();
        assert_eq!(out, dir.path().join("ellrin notes.pdf"));
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-fake");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "no temp file left");
    }

    #[test]
    fn refuses_existing_without_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let docx = docx_in(dir.path());
        let pdf = dir.path().join("ellrin notes.pdf");
        std::fs::write(&pdf, b"old").unwrap();
        let e = make_pdf(&Fake::new(Ready::Yes), "d1", &docx, "127.0.0.1:1", false).unwrap_err();
        assert_eq!(e.0, StatusCode::CONFLICT);
        assert_eq!(std::fs::read(&pdf).unwrap(), b"old");
        make_pdf(&Fake::new(Ready::Yes), "d1", &docx, "127.0.0.1:1", true).unwrap();
        assert_eq!(std::fs::read(&pdf).unwrap(), b"%PDF-fake");
    }
}
