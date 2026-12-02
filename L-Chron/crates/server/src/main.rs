//! Browser mode: `cargo run -p ch-server`, then open the printed address.
//! `--port N` or `PORT` picks a port (default: a free one); `LORECHRON_DATA` moves the data folder.

use std::path::PathBuf;

/// `L-Chron/` of this checkout (where `web/` lives).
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
                eprintln!("ch-server: unknown argument `{other}`");
                std::process::exit(2);
            }
        }
    }
    let app = app_dir();
    let home = lore_home::Home::discover(&app);
    let data = match std::env::var_os("LORECHRON_DATA").filter(|v| !v.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => match home.seed_app("LoreChron") {
            Ok(Some(d)) => d,
            Ok(None) => app.join("../private/LoreChron"),
            Err(e) => {
                eprintln!("ch-server: private/LoreChron: {e}");
                app.join("../private/LoreChron")
            }
        },
    };
    let cache = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("LoreChron");
    let web = app.join("web");
    eprintln!("L-Chron data: {} · cache: {} · web: {}", data.display(), cache.display(), web.display());
    let shared = ch_server::state(Some(home), data, cache, web);
    let (addr, serve) = ch_server::bind(shared, port).await.expect("bind 127.0.0.1");
    eprintln!("L-Chron on http://{addr}");
    tokio::select! {
        r = serve => r.expect("server"),
        _ = tokio::signal::ctrl_c() => {}
    }
    ch_server::llm::Models::quit();
}
