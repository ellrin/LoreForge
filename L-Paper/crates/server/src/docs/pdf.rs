//! Package S6b (docs/word-mode.md §7): a PDF beside the Word file, printed by headless Chrome
//! from ui/docx/print.html. The route's logic is `make_pdf`, which takes a `&dyn Chrome` so
//! tests use a fake; `RealChrome` follows L-Slide's `run_chrome` rules.

use super::*;
use std::path::Path as FsPath;
use std::time::Duration;

/// How long one Chrome run may take before its whole process group is killed.
const DUMP_LIMIT: Duration = Duration::from_secs(60);
const PRINT_LIMIT: Duration = Duration::from_secs(180);

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/docs/{id}/pdf", post(make_pdf_route))
}

/// What the route needs from a browser; tests put a fake in.
pub trait Chrome {
    /// The page's DOM after scripts ran (`--dump-dom`).
    fn dump_dom(&self, url: &str, limit: Duration) -> Result<String, String>;
    /// Print the page to `out` (`--print-to-pdf`).
    fn print_pdf(&self, url: &str, out: &FsPath, limit: Duration) -> Result<(), String>;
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

fn dump_args(url: &str) -> Vec<String> {
    let mut a = base_args();
    a.extend(["--dump-dom".to_string(), "--virtual-time-budget=15000".to_string(), url.to_string()]);
    a
}

fn print_args(url: &str, out: &FsPath) -> Vec<String> {
    let mut a = base_args();
    a.extend([
        "--no-pdf-header-footer".to_string(),
        "--virtual-time-budget=15000".to_string(),
        "--run-all-compositor-stages-before-draw".to_string(),
        format!("--print-to-pdf={}", out.display()),
        url.to_string(),
    ]);
    a
}

/// The page the PDF is printed from.
fn print_url(base: &str, id: &str) -> String {
    let enc: String = id.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("http://{}/docx/print.html?id={enc}", base.trim_end_matches('/'))
}

// ---- the page's state ----

#[derive(Debug, PartialEq)]
enum Ready {
    Yes,
    Error(String),
    No,
}

/// The value of attribute `name` inside the `<html ...>` start tag of a dumped DOM.
fn html_attr(dom: &str, name: &str) -> Option<String> {
    let start = dom.find("<html")?;
    let tag = &dom[start..];
    let tag = &tag[..tag.find('>')?];
    let key = format!("{name}=");
    let mut from = 0;
    while let Some(i) = tag[from..].find(&key) {
        let at = from + i;
        if tag[..at].chars().last().is_some_and(|c| c.is_whitespace()) {
            let rest = &tag[at + key.len()..];
            let q = rest.chars().next()?;
            if q == '"' || q == '\'' {
                let body = &rest[1..];
                return Some(unescape(&body[..body.find(q)?]));
            }
            return Some(rest.split_whitespace().next().unwrap_or("").to_string());
        }
        from = at + key.len();
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

fn ready_state(dom: &str) -> Ready {
    match html_attr(dom, "data-ready").as_deref() {
        Some("1") => Ready::Yes,
        Some("error") => Ready::Error(html_attr(dom, "data-error").unwrap_or_default()),
        _ => Ready::No,
    }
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
    let dom = chrome.dump_dom(&url, DUMP_LIMIT).map_err(|e| failure(StatusCode::INTERNAL_SERVER_ERROR, format!("Chrome 失敗：{e}")))?;
    match ready_state(&dom) {
        Ready::Yes => {}
        Ready::Error(msg) => return Err(failure(StatusCode::UNPROCESSABLE_ENTITY, if msg.is_empty() { "文件載入失敗".to_string() } else { msg })),
        Ready::No => return Err(failure(StatusCode::GATEWAY_TIMEOUT, "文件沒有載入完成")),
    }
    let stem = docx.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
    let tmp = out.with_file_name(format!(".{stem}.printing-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let printed = chrome.print_pdf(&url, &tmp, PRINT_LIMIT).and_then(|_| if tmp.is_file() { Ok(()) } else { Err("沒有產生 PDF".to_string()) });
    if let Err(e) = printed {
        let _ = std::fs::remove_file(&tmp);
        return Err(failure(StatusCode::INTERNAL_SERVER_ERROR, format!("Chrome 失敗：{e}")));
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

    /// Run once; stdout goes to a file (returned as text), stdin closed, own process group,
    /// the whole group killed on timeout and afterwards.
    fn run(&self, args: &[String], limit: Duration) -> Result<String, String> {
        use std::process::{Command, Stdio};
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let base = std::env::temp_dir().join(format!("pc-chrome-{}-{stamp}", std::process::id()));
        let (outf, errf) = (base.with_extension("out"), base.with_extension("err"));
        let open = |p: &FsPath| std::fs::File::create(p).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut cmd = Command::new(&self.0);
        cmd.args(args).stdin(Stdio::null()).stdout(open(&outf)).stderr(open(&errf));
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let start = std::time::Instant::now();
        let done = loop {
            match child.try_wait() {
                Ok(Some(_)) => break true,
                Ok(None) if start.elapsed() >= limit => break false,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break false,
            }
        };
        kill_group(&mut child);
        let text = std::fs::read_to_string(&outf).unwrap_or_default();
        let last = std::fs::read_to_string(&errf).ok().and_then(|t| t.lines().filter(|l| !l.contains("dbus")).last().map(str::to_string)).unwrap_or_default();
        let _ = std::fs::remove_file(&outf);
        let _ = std::fs::remove_file(&errf);
        if done { Ok(text) } else { Err(format!("超過 {} 秒沒有完成，已停止 {last}", limit.as_secs())) }
    }
}

/// Kill Chrome and everything it started (its process group on Unix).
fn kill_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // The group id is the child's pid (process_group(0)); no libc dependency needed.
        let _ = std::process::Command::new("/bin/kill").args(["-KILL", "--", &format!("-{}", child.id())]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl Chrome for RealChrome {
    fn dump_dom(&self, url: &str, limit: Duration) -> Result<String, String> {
        self.run(&dump_args(url), limit)
    }
    fn print_pdf(&self, url: &str, out: &FsPath, limit: Duration) -> Result<(), String> {
        self.run(&print_args(url, out), limit).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        dom: String,
        calls: Mutex<Vec<String>>,
    }
    impl Fake {
        fn new(dom: &str) -> Fake {
            Fake { dom: dom.to_string(), calls: Mutex::new(vec![]) }
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }
    impl Chrome for Fake {
        fn dump_dom(&self, url: &str, _l: Duration) -> Result<String, String> {
            self.calls.lock().unwrap().push(format!("dump {url}"));
            Ok(self.dom.clone())
        }
        fn print_pdf(&self, url: &str, out: &FsPath, _l: Duration) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("print {url}"));
            std::fs::write(out, b"%PDF-fake").map_err(|e| e.to_string())
        }
    }

    const READY: &str = r#"<!DOCTYPE html><html lang="en" data-ready="1"><body></body></html>"#;

    fn docx_in(dir: &FsPath) -> PathBuf {
        let p = dir.join("ellrin notes.docx");
        std::fs::write(&p, b"PK").unwrap();
        p
    }

    #[test]
    fn args_and_ready_check() {
        let d = dump_args("http://127.0.0.1:1/x");
        assert!(d.contains(&"--headless=new".to_string()) && d.contains(&"--dump-dom".to_string()) && d.contains(&"--virtual-time-budget=15000".to_string()));
        assert!(!d.iter().any(|a| a.starts_with("--user-data-dir")));
        assert_eq!(d.last().unwrap(), "http://127.0.0.1:1/x");
        let p = print_args("http://h/", FsPath::new("/t/o.pdf"));
        assert!(p.contains(&"--no-pdf-header-footer".to_string()) && p.contains(&"--print-to-pdf=/t/o.pdf".to_string()));
        assert!(!p.iter().any(|a| a.starts_with("--user-data-dir")));
        assert_eq!(print_url("127.0.0.1:5173", "a b/1"), "http://127.0.0.1:5173/docx/print.html?id=a%20b%2F1");
        assert_eq!(ready_state(READY), Ready::Yes);
        assert_eq!(ready_state(r#"<html data-error="HTTP &quot;404&quot;" data-ready="error">"#), Ready::Error("HTTP \"404\"".into()));
        assert_eq!(ready_state("<html lang=en><body data-ready=\"1\">"), Ready::No);
        assert_eq!(ready_state("<html>"), Ready::No);
    }

    #[test]
    fn refuses_when_page_not_ready() {
        let dir = tempfile::tempdir().unwrap();
        let docx = docx_in(dir.path());
        let f = Fake::new("<html><body></body></html>");
        let e = make_pdf(&f, "d1", &docx, "127.0.0.1:1", false).unwrap_err();
        assert_eq!(e.0, StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(e.1["error"], "文件沒有載入完成");
        let f = Fake::new(r#"<html data-ready="error" data-error="HTTP 404">"#);
        let e = make_pdf(&f, "d1", &docx, "127.0.0.1:1", false).unwrap_err();
        assert_eq!((e.0, e.1["error"].as_str().unwrap()), (StatusCode::UNPROCESSABLE_ENTITY, "HTTP 404"));
        // never printed, nothing left beside the file
        assert!(f.calls().iter().all(|c| c.starts_with("dump")));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        // ready: printed to the name beside the file, no temp left
        let f = Fake::new(READY);
        let out = make_pdf(&f, "d1", &docx, "127.0.0.1:1", false).unwrap();
        assert_eq!(out, dir.path().join("ellrin notes.pdf"));
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-fake");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn refuses_existing_without_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let docx = docx_in(dir.path());
        let pdf = dir.path().join("ellrin notes.pdf");
        std::fs::write(&pdf, b"old").unwrap();
        let f = Fake::new(READY);
        let e = make_pdf(&f, "d1", &docx, "127.0.0.1:1", false).unwrap_err();
        assert_eq!(e.0, StatusCode::CONFLICT);
        assert_eq!(e.1["error"], "已經有同名的 PDF");
        assert_eq!(e.1["path"], pdf.display().to_string());
        assert_eq!(std::fs::read(&pdf).unwrap(), b"old");
        assert!(f.calls().is_empty());
        make_pdf(&f, "d1", &docx, "127.0.0.1:1", true).unwrap();
        assert_eq!(std::fs::read(&pdf).unwrap(), b"%PDF-fake");
    }
}
