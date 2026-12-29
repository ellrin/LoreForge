// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{AppHandle, DragDropEvent, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// `lore-lc://` links that arrive (Finder, another Lore app) before the local server runs are
/// queued here and opened once it does.
#[derive(Default)]
struct Links {
    addr: Mutex<Option<SocketAddr>>,
    pending: Mutex<Vec<url::Url>>,
}

/// The page address a `lore-lc://` link stands for: `lore-lc://meeting/<id>` → `/?meeting=<id>`
/// (that meeting, as the server lists it), `lore-lc://research/<id>` → `/?research=<id>` (a new meeting
/// about that research). Anything else, including a link whose id is not a valid
/// meeting id, is the home page `/`.
fn link_page(u: &url::Url) -> String {
    const HOME: &str = "/";
    if let Some(id) = u.path().trim_matches('/').split('/').next().filter(|_| u.scheme() == "lore-lc" && u.host_str() == Some("research"))
        && !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return format!("/?research={id}");
    }
    if u.scheme() != "lore-lc" || u.host_str() != Some("meeting") {
        return HOME.into();
    }
    let mut segs = u.path().trim_matches('/').split('/');
    match (segs.next(), segs.next()) {
        // exactly one segment after `meeting`: valid ids are lowercase letters, digits and `-`,
        // so nothing in it needs percent-encoding
        (Some(id), None) if lc_core::text::valid_id(id) => format!("/?meeting={id}"),
        _ => HOME.into(),
    }
}

fn open_link(app: &AppHandle, u: url::Url) {
    let st = app.state::<Links>();
    let Some(addr) = *st.addr.lock().unwrap_or_else(|e| e.into_inner()) else {
        st.pending.lock().unwrap_or_else(|e| e.into_inner()).push(u);
        return;
    };
    navigate(app, addr, &link_page(&u));
}

/// Started by another Lore app that only needs this server (`open -g -a … --args --background`):
/// the window stays hidden until a link arrives or the Dock icon is clicked.
fn is_background<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().skip(1).any(|a| a.as_ref() == "--background")
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn navigate(app: &AppHandle, addr: SocketAddr, page: &str) {
    if let Ok(target) = url::Url::parse(&format!("http://{addr}{page}"))
        && let Some(w) = app.get_webview_window("main")
    {
        let _ = w.navigate(target);
    }
    show_main(app);
}

/// The extensions the native 「檔案」 filter offers: what a meeting can read.
fn dialog_extensions() -> &'static [&'static str] {
    &lc_server::contents::EXTENSIONS
}

/// Answers a dialog request. `files` opens the multi-file dialog with the readable extensions;
/// `folder` opens the folder picker; any other kind picks nothing and opens nothing.
fn answer_dialog(req: &lc_server::DialogReq, pick_files_fn: impl FnOnce(&[&str]) -> Vec<PathBuf>, pick_folder_fn: impl FnOnce() -> Option<PathBuf>) -> Vec<PathBuf> {
    match req.kind.as_str() {
        "files" => pick_files_fn(dialog_extensions()),
        "folder" => pick_folder_fn().into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The native open dialog: several files at once, one filter. Blocks until the author chose;
/// empty = cancelled.
fn pick_files(app: &AppHandle, extensions: &[&str]) -> Vec<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    app.dialog()
        .file()
        .add_filter("檔案", extensions)
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect()
}

/// The native folder dialog: one project folder. Blocks until the author chose; None = cancelled.
fn pick_folder(app: &AppHandle) -> Option<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok())
}

/// The script that hands dropped files to the page: `window.LCDrop(["/path/a.pdf", …])`, run only
/// if the page defines it (it does while the entrance's template is open). The paths go in as a
/// JSON array, so quotes, backslashes and non-ASCII names are safe; folders are passed as they are
/// (the server says what it cannot read).
fn drop_call(paths: &[PathBuf]) -> String {
    let list: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
    // JSON allows U+2028 and U+2029 inside a string, older script engines do not
    let json = json.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    let f = lc_server::DROP_CALL;
    format!("window.{f}&&window.{f}({json})")
}

/// `L-Council/` of this checkout (where `web/` lives when the app runs from the repository).
fn repo_app_dir() -> PathBuf {
    discovery_dir(option_env!("LOREFORGE_BUILD_HOME"))
}

fn discovery_dir(local_build_root: Option<&str>) -> PathBuf {
    let p = match local_build_root.filter(|v| !v.is_empty()) {
        Some(root) => PathBuf::from(root).join("L-Council"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    p.canonicalize().unwrap_or(p)
}

fn main() {
    let built = tauri::Builder::default()
        .setup(|app| {
            // Bundled app: web/ ships as a resource. `cargo run` / `tauri dev`: the repository folder.
            let repo_app = repo_app_dir();
            let web = app
                .path()
                .resource_dir()
                .ok()
                .map(|d| d.join("web"))
                .filter(|w| w.join("index.html").exists())
                .unwrap_or_else(|| repo_app.join("web"));

            let home = lore_home::Home::discover(&repo_app);
            let data = match std::env::var_os("LORECOUNCIL_DATA").filter(|v| !v.is_empty()) {
                Some(d) => PathBuf::from(d),
                None => match home.seed_app("LoreCouncil") {
                    Ok(Some(d)) => d,
                    Ok(None) => repo_app.join("../private/LoreCouncil"),
                    Err(e) => {
                        eprintln!("L-Council: private/LoreCouncil: {e}");
                        repo_app.join("../private/LoreCouncil")
                    }
                },
            };
            let cache = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("LoreCouncil");
            let shared = lc_server::state(Some(home), data, cache, web);

            // The native dialog of 「加入檔案」 (the page has no Tauri IPC: it asks the local
            // server, which calls this). Set before the window opens.
            let dlg = app.handle().clone();
            let _ = shared.dialog.set(std::sync::Arc::new(move |req: lc_server::DialogReq| {
                answer_dialog(&req, |extensions| pick_files(&dlg, extensions), || pick_folder(&dlg))
            }));

            // The server runs on its own runtime thread for the life of the app.
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let rt = match tokio::runtime::Runtime::new() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                rt.block_on(async move {
                    match lc_server::bind(shared, 0).await {
                        Ok((addr, serve)) => {
                            let _ = tx.send(Ok(addr));
                            if let Err(e) = serve.await {
                                eprintln!("L-Council server stopped: {e}");
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                        }
                    }
                });
            });
            let addr = rx.recv()??;

            let url = url::Url::parse(&format!("http://{addr}/"))?;
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("L-Council")
                .visible(!is_background(std::env::args()))
                .inner_size(1400.0, 900.0)
                .min_inner_size(920.0, 620.0)
                .build()?;
            // Files dropped on the window go to the page, which has no Tauri IPC (the window's
            // drag-drop handler is on by default, and it keeps the webview from opening the file).
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event
                    && !paths.is_empty()
                    && let Some(w) = handle.get_webview_window("main")
                {
                    let _ = w.eval(drop_call(paths));
                }
            });
            // The first launch asks every permission the app needs (microphone, speech), once, in
            // the background; answered ones are never asked again (later: 設定 → 一般 → 權限).
            lore_shell::permissions::ask_at_launch();

            // links that arrived while starting up: one page at a time, the last one wins
            *app.state::<Links>().addr.lock().unwrap_or_else(|e| e.into_inner()) = Some(addr);
            let pending: Vec<url::Url> = std::mem::take(&mut *app.state::<Links>().pending.lock().unwrap_or_else(|e| e.into_inner()));
            if let Some(u) = pending.into_iter().last() {
                open_link(app.handle(), u);
            }
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(Links::default())
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(e) => {
            eprintln!("L-Council: 無法啟動視窗：{e}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // this app's hold on the shared local model goes (the last user stops the server)
            lc_server::llm::Models::quit();
            return;
        }
        // Clicking the Dock icon of a background-started app unhides and focuses the window.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show_main(app);
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let RunEvent::Opened { urls } = event {
            for u in urls.into_iter().filter(|u| u.scheme() == "lore-lc") {
                open_link(app, u);
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = (app, event);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> String {
        link_page(&url::Url::parse(s).unwrap())
    }

    #[test]
    fn a_link_becomes_the_page_address() {
        assert_eq!(p("lore-lc://meeting/m0sample"), "/?meeting=m0sample");
        assert_eq!(p("lore-lc://meeting/m0sample/"), "/?meeting=m0sample");
        assert_eq!(p("lore-lc://research/p_ab1"), "/?research=p_ab1");
        assert_eq!(p("lore-lc://meeting/2026-12-05-a?x=1#y"), "/?meeting=2026-12-05-a");
        // the home page: no meeting, a bad id, more than an id, another host, another scheme
        assert_eq!(p("lore-lc://"), "/");
        assert_eq!(p("lore-lc://meeting"), "/");
        assert_eq!(p("lore-lc://meeting/"), "/");
        assert_eq!(p("lore-lc://meeting/Bad_Id"), "/");
        assert_eq!(p("lore-lc://meeting/-leading"), "/");
        assert_eq!(p("lore-lc://meeting/a%2Fb"), "/");
        assert_eq!(p("lore-lc://meeting/..%2F..%2Fx"), "/");
        assert_eq!(p(&format!("lore-lc://meeting/{}", "a".repeat(41))), "/");
        assert_eq!(p("lore-lc://meeting/a/b"), "/");
        assert_eq!(p("lore-lc://other/m0sample"), "/");
        assert_eq!(p("lore-pc://meeting/m0sample"), "/");
    }

    #[test]
    fn the_dialog_filter_lists_what_a_meeting_can_read() {
        let got = dialog_extensions();
        assert_eq!(got, lc_server::contents::EXTENSIONS);
        for want in ["pdf", "txt", "md", "docx", "pptx"] {
            assert!(got.contains(&want), "{want} missing");
        }
        // the dialog's filter takes bare, lower-case extensions, each once
        for (i, e) in got.iter().enumerate() {
            assert!(!e.is_empty() && !e.starts_with('.') && *e == e.to_lowercase(), "{e}");
            assert!(!got[..i].contains(e), "{e} twice");
        }
        // a `files` request opens the dialog with exactly those
        let mut offered: Vec<String> = Vec::new();
        let chosen = answer_dialog(
            &lc_server::DialogReq { kind: "files".into() },
            |ext| {
                offered = ext.iter().map(|e| e.to_string()).collect();
                vec![PathBuf::from("/tmp/ellrin/a.pdf"), PathBuf::from("/tmp/ellrin/b.md")]
            },
            || panic!("must not open folder dialog"),
        );
        assert_eq!(offered, got);
        assert_eq!(chosen, [PathBuf::from("/tmp/ellrin/a.pdf"), PathBuf::from("/tmp/ellrin/b.md")]);
        // cancelled = nothing
        assert!(answer_dialog(&lc_server::DialogReq { kind: "files".into() }, |_| Vec::new(), || panic!("must not open folder dialog")).is_empty());
        // a `folder` request opens the folder picker
        let folder = answer_dialog(
            &lc_server::DialogReq { kind: "folder".into() },
            |_| panic!("must not open files dialog"),
            || Some(PathBuf::from("/tmp/ellrin/project")),
        );
        assert_eq!(folder, [PathBuf::from("/tmp/ellrin/project")]);
    }

    #[test]
    fn another_kind_of_dialog_picks_nothing() {
        for kind in ["pdf", "", "Files", "Folder"] {
            let got = answer_dialog(&lc_server::DialogReq { kind: kind.into() }, |_| panic!("`{kind}` must not open a dialog"), || panic!("`{kind}` must not open a dialog"));
            assert!(got.is_empty(), "{kind}");
        }
    }

    #[test]
    fn the_drop_script_calls_the_page_with_the_paths_as_json() {
        let paths = vec![
            PathBuf::from("/Users/ellrin/Docs/a \"quoted\" name.pdf"),
            PathBuf::from("C:\\Users\\ellrin\\my file.pdf"),
            PathBuf::from("/Users/ellrin/文件/行道樹 報告.md"),
            PathBuf::from("/Users/ellrin/folder"),
            PathBuf::from("/Users/ellrin/line\u{2028}sep.txt"),
        ];
        let script = drop_call(&paths);
        let head = format!("window.{0}&&window.{0}(", lc_server::DROP_CALL);
        assert!(script.starts_with(&head) && script.ends_with(')'), "{script}");
        let arg = &script[head.len()..script.len() - 1];
        // the page only runs it when it defines the function, and one script is one line
        assert!(!script.contains('\n') && !script.contains('\u{2028}') && !script.contains('\u{2029}'));
        let back: Vec<String> = serde_json::from_str(arg).unwrap();
        let want: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(back, want);
    }

    #[test]
    fn info_plist_has_the_two_voice_lines_and_the_link_scheme() {
        let plist = include_str!("../Info.plist");
        assert!(plist.contains("CFBundleURLTypes") && plist.contains("<string>lore-lc</string>"));
        // each usage key is followed by a non-empty Traditional Chinese line
        for key in ["NSMicrophoneUsageDescription", "NSSpeechRecognitionUsageDescription"] {
            let after = plist.split_once(&format!("<key>{key}</key>")).unwrap_or_else(|| panic!("{key} missing")).1;
            let line = after.split_once("<string>").and_then(|(_, r)| r.split_once("</string>")).unwrap_or_else(|| panic!("{key} has no string")).0;
            assert!(!line.trim().is_empty() && line.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "{key}: {line}");
            assert!(line.chars().count() <= 30, "{key} must be one short line: {line}");
        }
    }

    #[test]
    fn the_example_roles_load() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreCouncil/roles");
        let mut roles: Vec<lc_core::Role> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_dir())
            .map(|p| {
                let text = std::fs::read_to_string(p.join("role.toml")).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                let mut role: lc_core::Role = toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                role.id = p.file_name().unwrap().to_string_lossy().into_owned();
                role
            })
            .collect();
        roles.sort_by(|a, b| a.id.cmp(&b.id));
        let ids: Vec<&str> = roles.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["echo", "expert", "scribe", "search", "user"]);
        for r in &roles {
            assert!(lc_core::text::valid_id(&r.id));
            assert!(!r.name.is_empty() && r.name.chars().count() <= 4, "{}: name {:?}", r.id, r.name);
            assert!(!r.traits.trim().is_empty(), "{}: traits", r.id);
            assert!(r.voice.is_empty(), "{}: no voice is set in the example", r.id);
            assert!(r.picture.is_none());
            assert_eq!(r.web, r.id == "search", "{}: only search has web", r.id);
            assert_eq!(r.edits, r.id == "echo", "{}: only echo has edits", r.id);
        }
        // they are the five neutral roles of the sample meeting: same names, kinds and traits
        for want in lc_core::sample::roles() {
            let got = roles.iter().find(|r| r.id == want.id).unwrap_or_else(|| panic!("{} missing", want.id));
            assert_eq!((&got.name, got.kind, &got.traits, got.speaks_first), (&want.name, want.kind, &want.traits, want.speaks_first), "{}", want.id);
        }
    }

    #[test]
    fn the_config_names_the_app() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["productName"], "L-Council");
        assert_eq!(conf["identifier"], "io.github.ellrin.lorecouncil");
        // the voice helper lore-voice built goes into Contents/MacOS, the page into resources
        assert_eq!(conf["bundle"]["macOS"]["files"]["MacOS/lore-voice-helper"], "bin/lore-voice-helper");
        assert_eq!(conf["bundle"]["resources"]["../../web"], "web");
        // one window, made in code (it loads the in-process server)
        assert_eq!(conf["app"]["windows"], serde_json::json!([]));
        // the identifier is the one the link scheme is registered under
        assert!(include_str!("../Info.plist").contains("<string>io.github.ellrin.lorecouncil</string>"));
    }
}

#[test]
fn isolated_build_discovers_the_permanent_checkout() {
    assert_eq!(discovery_dir(Some("")), discovery_dir(None));
    assert!(discovery_dir(Some("local-build-fixture")).ends_with("local-build-fixture/L-Council"));
}

#[test]
fn background_cli_flag_is_detected() {
    assert!(is_background(["lorecouncil", "--background"]));
    assert!(is_background(["lorecouncil", "--foo", "--background"]));
    assert!(!is_background(["lorecouncil"]));
    assert!(!is_background(["--background"]));
}
