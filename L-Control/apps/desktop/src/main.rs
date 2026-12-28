#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
            let repo = repo.canonicalize().unwrap_or(repo);
            let web = app.path().resource_dir().ok().map(|d| d.join("web")).filter(|w| w.join("index.html").exists()).unwrap_or_else(|| repo.join("web"));
            let state = ct_server::app(lore_home::Home::discover(&repo), web);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                rt.block_on(async move {
                    match ct_server::bind(state, 0).await {
                        Ok((addr, serve)) => {
                            let _ = tx.send(Ok(addr));
                            if let Err(e) = serve.await {
                                eprintln!("L-Control server stopped: {e}");
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                        }
                    }
                });
            });
            let addr = rx.recv()??;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url::Url::parse(&format!("http://{addr}/"))?))
                .title("L-Control")
                .inner_size(1280.0, 820.0)
                .min_inner_size(760.0, 560.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running L-Control");
}
