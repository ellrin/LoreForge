//! Browser mode: `cargo run -p lc-server`, then open the printed address.
//! `--port N` or `PORT` picks a port (default: a free one); `LORECOUNCIL_DATA` moves the data folder.

use std::path::PathBuf;

/// `L-Council/` of this checkout (where `web/` lives).
fn app_dir() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    p.canonicalize().unwrap_or(p)
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                port = args.get(i + 1).and_then(|p| p.parse().ok()).expect("--port needs a number");
                i += 2;
            }
            other => {
                eprintln!("lc-server: unknown argument `{other}`");
                std::process::exit(2);
            }
        }
    }
    let app = app_dir();
    let home = lore_home::Home::discover(&app);
    let data = match std::env::var_os("LORECOUNCIL_DATA").filter(|v| !v.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => match home.seed_app("LoreCouncil") {
            Ok(Some(d)) => d,
            Ok(None) => app.join("../private/LoreCouncil"),
            Err(e) => {
                eprintln!("lc-server: private/LoreCouncil: {e}");
                app.join("../private/LoreCouncil")
            }
        },
    };
    let cache = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("LoreCouncil");
    let web = app.join("web");
    eprintln!("L-Council data: {} · cache: {} · web: {}", data.display(), cache.display(), web.display());
    let shared = lc_server::state(Some(home), data, cache, web);
    let (addr, serve) = lc_server::bind(shared, port).await.expect("bind 127.0.0.1");
    eprintln!("L-Council on http://{addr}");
    tokio::select! {
        r = serve => r.expect("server"),
        _ = tokio::signal::ctrl_c() => {}
    }
    lc_server::llm::Models::quit();
}
