// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

/// `lore-lc://` links that arrive (Finder, another Lore app) before the local server runs are
/// queued here and opened once it does.
#[derive(Default)]
struct Links {
    addr: Mutex<Option<SocketAddr>>,
    pending: Mutex<Vec<url::Url>>,
}

/// The page address a `lore-lc://` link stands for: `lore-lc://meeting/<id>` → `/?meeting=<id>`
/// (that meeting, as the server lists it). Anything else, including a link whose id is not a valid
/// meeting id, is the home page `/`.
fn link_page(u: &url::Url) -> String {
    const HOME: &str = "/";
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

fn navigate(app: &AppHandle, addr: SocketAddr, page: &str) {
    if let Ok(target) = url::Url::parse(&format!("http://{addr}{page}"))
        && let Some(w) = app.get_webview_window("main")
    {
        let _ = w.navigate(target);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// `L-Council/` of this checkout (where `web/` lives when the app runs from the repository).
fn repo_app_dir() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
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
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("L-Council")
                .inner_size(1400.0, 900.0)
                .min_inner_size(920.0, 620.0)
                .build()?;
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
