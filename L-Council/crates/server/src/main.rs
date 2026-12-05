//! Browser mode: `cargo run -p lc-server`, then open the printed address.
//! `--port N` or `PORT` picks a port (default: a free one); `LORECOUNCIL_DATA` moves the data folder.
//!
//! A trial server for a test that must not touch the author's real apps (scripts/e2e, "Run a real
//! meeting"): `LORECOUNCIL_CACHE=<dir>` moves the cache folder (jobs, downloads, the contents
//! cache; default `<OS data dir>/LoreCouncil`), and `LORECOUNCIL_ALONE=1` turns off everything that
//! reaches another app: no import into a running L-Reader, no L-Paper, no card saved to L-Brain,
//! no voice, no L-Echo, no port registered in ports.json. The real models and the network stay on.
//! With `LORECOUNCIL_ALONE=1` both `LORECOUNCIL_DATA` and `LORECOUNCIL_CACHE` must be set: the
//! server exits otherwise and never falls back to the real folders.

use std::path::PathBuf;

/// What the environment asks for (`LORECOUNCIL_DATA`, `LORECOUNCIL_CACHE`, `LORECOUNCIL_ALONE`).
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    alone: bool,
    data: Option<PathBuf>,
    cache: Option<PathBuf>,
}

impl Plan {
    /// Is a finished literature search handed to a running L-Reader?
    fn imports_into_reader(&self) -> bool {
        !self.alone
    }

    /// Is this server's port written to ports.json (so other apps find it)?
    fn registers_port(&self) -> bool {
        !self.alone
    }
}

/// `alone`: the value of `LORECOUNCIL_ALONE` (only `1` and `true` switch it on). Alone needs both
/// folders, so that nothing can fall back to the author's real ones.
fn plan(alone: Option<&str>, data: Option<PathBuf>, cache: Option<PathBuf>) -> Result<Plan, String> {
    let alone = matches!(alone.map(str::trim), Some("1") | Some("true"));
    let data = data.filter(|p| !p.as_os_str().is_empty());
    let cache = cache.filter(|p| !p.as_os_str().is_empty());
    if alone && (data.is_none() || cache.is_none()) {
        let missing: Vec<&str> = [("LORECOUNCIL_DATA", data.is_none()), ("LORECOUNCIL_CACHE", cache.is_none())].iter().filter(|x| x.1).map(|x| x.0).collect();
        return Err(format!("LORECOUNCIL_ALONE=1 needs its own folders: set {} (the real folders are never used alone)", missing.join(" and ")));
    }
    Ok(Plan { alone, data, cache })
}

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
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let plan = match plan(env("LORECOUNCIL_ALONE").and_then(|v| v.into_string().ok()).as_deref(), env("LORECOUNCIL_DATA").map(PathBuf::from), env("LORECOUNCIL_CACHE").map(PathBuf::from)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("lc-server: {e}");
            std::process::exit(2);
        }
    };
    let app = app_dir();
    let home = lore_home::Home::discover(&app);
    let data = match plan.data.clone() {
        Some(d) => d,
        None => match home.seed_app("LoreCouncil") {
            Ok(Some(d)) => d,
            Ok(None) => app.join("../private/LoreCouncil"),
            Err(e) => {
                eprintln!("lc-server: private/LoreCouncil: {e}");
                app.join("../private/LoreCouncil")
            }
        },
    };
    let cache = plan.cache.clone().unwrap_or_else(|| dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("LoreCouncil"));
    let web = app.join("web");
    eprintln!("L-Council data: {} · cache: {} · web: {}", data.display(), cache.display(), web.display());
    if plan.alone {
        eprintln!("L-Council alone: reader import {} · port registered {} · no L-Paper, L-Brain save, voice or L-Echo", plan.imports_into_reader(), plan.registers_port());
    }
    let shared = if plan.alone { lc_server::state_alone(Some(home), data, cache, web) } else { lc_server::state(Some(home), data, cache, web) };
    let (addr, serve) = lc_server::bind(shared, port).await.expect("bind 127.0.0.1");
    eprintln!("L-Council on http://{addr}");
    tokio::select! {
        r = serve => r.expect("server"),
        _ = tokio::signal::ctrl_c() => {}
    }
    lc_server::llm::Models::quit();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alone_needs_both_folders() {
        let some = |p: &str| Some(PathBuf::from(p));
        for (data, cache) in [(None, None), (some("/x/data"), None), (None, some("/x/cache")), (some(""), some("/x/cache")), (some("/x/data"), some(""))] {
            let e = plan(Some("1"), data, cache).unwrap_err();
            assert!(e.contains("LORECOUNCIL_"), "{e}");
        }
        assert!(plan(Some("1"), None, None).unwrap_err().contains("LORECOUNCIL_DATA and LORECOUNCIL_CACHE"));
        assert!(plan(Some("true"), some("/x/data"), None).unwrap_err().contains("LORECOUNCIL_CACHE"));
        let ok = plan(Some("1"), some("/x/data"), some("/x/cache")).unwrap();
        assert_eq!((ok.data, ok.cache), (some("/x/data"), some("/x/cache")));
        // not alone: no folder is required (the real ones are the default) and a cache may be moved alone
        assert_eq!(plan(None, None, None).unwrap(), Plan { alone: false, data: None, cache: None });
        assert_eq!(plan(Some("0"), None, some("/x/cache")).unwrap().cache, some("/x/cache"));
        assert!(!plan(Some(""), None, None).unwrap().alone);
    }

    #[test]
    fn alone_turns_off_the_reader_and_the_port() {
        let alone = plan(Some("1"), Some("/x/data".into()), Some("/x/cache".into())).unwrap();
        assert!(alone.alone && !alone.imports_into_reader() && !alone.registers_port());
        let normal = plan(None, Some("/x/data".into()), None).unwrap();
        assert!(!normal.alone && normal.imports_into_reader() && normal.registers_port());
    }
}
