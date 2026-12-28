//! The shared LoreForge shell (`docs/shell.md`): `commons/ui/icons.js`, `base.css`,
//! `shell.js`, `makedeck.js`, `choices.js`, `makebook.js`, `polish.js`, `findfile.js`, `selection.js`, `focus.js`, `research.js` and `addcard.js` (with [`findfile`], 搜尋檔案 through L-Echo, and [`selection`], selected text through L-Echo), compiled in like `lore_home::theme`, so an app server only needs
//! these routes:
//!
//! ```ignore
//! for (path, mime, body) in lore_shell::FILES { router = router.route(path, get(move || async move { ([("content-type", *mime)], *body) })); }
//! ```
//!
//! The pages load them after theme.css / theme.js:
//! `theme.css → base.css → styles.css` and `theme.js → icons.js → shell.js → app.js`.
//! The app's own copy of icons.js goes away (both declare `ICONS`).

#[cfg(feature = "web")]
pub mod findfile;
#[cfg(feature = "web")]
pub mod focus;
#[cfg(feature = "web")]
pub mod guard;
#[cfg(feature = "web")]
pub mod pageedit;
pub mod permissions;
#[cfg(feature = "web")]
pub mod selection;

/// `commons/ui/icons.js`: the union icon set (`ICONS`, `icon`, `paintIcons`, `iconButton`).
pub const ICONS_JS: &str = include_str!("../../../ui/icons.js");
/// `commons/ui/base.css`: buttons, menus, dialogs, toast, blocks, top bar, drawers.
pub const BASE_CSS: &str = include_str!("../../../ui/base.css");
/// `commons/ui/shell.js`: `LoreShell` (top bar, settings, toast, ask, engine chip) and `LoreLinks`.
pub const SHELL_JS: &str = include_str!("../../../ui/shell.js");
/// `commons/ui/makedeck.js`: `LoreMakeDeck`, the 做成簡報 button and card (apps with papers mount it).
pub const MAKEDECK_JS: &str = include_str!("../../../ui/makedeck.js");
/// `commons/ui/choices.js`: `LoreChoices.cards` / `.mic`, the interview's candidate-answer cards and the hold-to-talk mic (L-Paper 對話; L-Slide).
pub const CHOICES_JS: &str = include_str!("../../../ui/choices.js");
/// `commons/ui/makebook.js`: `LoreMakeBook`, the 寫 review button and card (L-Paper's 寫書; L-Reader mounts it).
pub const MAKEBOOK_JS: &str = include_str!("../../../ui/makebook.js");
/// `commons/ui/polish.js`: `LorePolish`, the 潤飾 dialog (lore-polish's `/api/polish*`, lore-voice's `/api/voice*`).
pub const POLISH_JS: &str = include_str!("../../../ui/polish.js");
/// `commons/ui/addcard.js`: `LoreAddCard.add`, 加入知識庫 for selected words = L-Reader's 一鍵加卡 (`lore_cards::router`'s `/api/lore/card`).
pub const ADDCARD_JS: &str = include_str!("../../../ui/addcard.js");
/// `commons/ui/findfile.js`: `LoreFindFile`, the 搜尋檔案 button (a find request to L-Echo, [`findfile`]).
pub const FINDFILE_JS: &str = include_str!("../../../ui/findfile.js");
/// `commons/ui/selection.js`: `LoreSelection.watch`, the page's selection handed to L-Echo and its rewrites applied ([`selection`]).
pub const SELECTION_JS: &str = include_str!("../../../ui/selection.js");
/// `commons/ui/focus.js`: `LoreFocus`, the window in front told to L-Echo (`LoreShell.focus`, started by `LoreShell.mount`).
pub const FOCUS_JS: &str = include_str!("../../../ui/focus.js");
/// `commons/ui/research.js`: `LoreResearch.page`, an app's part of one piece of research (docs/research-flow.md).
pub const RESEARCH_JS: &str = include_str!("../../../ui/research.js");

/// `(route, content type, body)` for each file.
pub const FILES: &[(&str, &str, &str)] = &[
    ("/icons.js", "text/javascript; charset=utf-8", ICONS_JS),
    ("/base.css", "text/css; charset=utf-8", BASE_CSS),
    ("/shell.js", "text/javascript; charset=utf-8", SHELL_JS),
    ("/makedeck.js", "text/javascript; charset=utf-8", MAKEDECK_JS),
    ("/choices.js", "text/javascript; charset=utf-8", CHOICES_JS),
    ("/makebook.js", "text/javascript; charset=utf-8", MAKEBOOK_JS),
    ("/polish.js", "text/javascript; charset=utf-8", POLISH_JS),
    ("/findfile.js", "text/javascript; charset=utf-8", FINDFILE_JS),
    ("/addcard.js", "text/javascript; charset=utf-8", ADDCARD_JS),
    ("/selection.js", "text/javascript; charset=utf-8", SELECTION_JS),
    ("/focus.js", "text/javascript; charset=utf-8", FOCUS_JS),
    ("/research.js", "text/javascript; charset=utf-8", RESEARCH_JS),
];

/// The names in `const ICONS = { … }` of an icons.js, in order (duplicates kept).
pub fn icon_names(src: &str) -> Vec<String> {
    icon_entries(src).into_iter().map(|(n, _)| n).collect()
}

/// `(name, svg body)` of every `  name: '…',` line in `const ICONS = { … };`.
fn icon_entries(src: &str) -> Vec<(String, String)> {
    let Some(start) = src.find("const ICONS = {") else { return Vec::new() };
    let rest = &src[start..];
    let end = rest.find("\n};").unwrap_or(rest.len());
    rest[..end]
        .lines()
        .skip(1)
        .filter_map(|l| {
            let l = l.trim();
            let (name, body) = l.split_once(": '")?;
            let body = body.strip_suffix("',")?;
            name.chars().all(|c| c.is_ascii_alphanumeric()).then(|| (name.to_string(), body.to_string()))
        })
        .collect()
}

/// `{ old: "new", … }` of `const ICON_ALIASES = { … };`.
pub fn icon_aliases(src: &str) -> Vec<(String, String)> {
    let Some(start) = src.find("const ICON_ALIASES = {") else { return Vec::new() };
    let rest = &src[start + "const ICON_ALIASES = {".len()..];
    let end = rest.find('}').unwrap_or(rest.len());
    rest[..end]
        .split(',')
        .filter_map(|kv| {
            let (k, v) = kv.split_once(':')?;
            Some((k.trim().to_string(), v.trim().trim_matches('"').to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    const APPS: [(&str, &str); 4] = [("L-Paper", "ui"), ("L-Slide", "web"), ("L-Reader", "web"), ("L-Brain", "web")];

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }
    fn union() -> BTreeSet<String> {
        icon_names(ICONS_JS).into_iter().collect()
    }
    fn known() -> BTreeSet<String> {
        let mut k = union();
        k.extend(icon_aliases(ICONS_JS).into_iter().map(|(a, _)| a));
        k
    }
    /// The app's own JS and HTML (not icons.js, not vendor/).
    fn app_sources(dir: &Path) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else { return out };
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if name == "icons.js" || !(name.ends_with(".js") || name.ends_with(".html")) {
                continue;
            }
            if let Ok(s) = std::fs::read_to_string(&p) {
                out.push((name, s));
            }
        }
        out
    }
    /// Identifiers right after each prefix, up to the closing quote.
    fn after(src: &str, prefix: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(i) = src[at..].find(prefix) {
            let s = at + i + prefix.len();
            let id: String = src[s..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            let close = src[s + id.len()..].chars().next();
            if !id.is_empty() && matches!(close, Some('"') | Some('\'') | Some('\\')) {
                out.push(id);
            }
            at = s;
        }
        out
    }
    const CALLS: [&str; 13] = [
        "data-icon=\"", "data-icon=\\\"", "data-icon='", "\"data-icon\": \"", "icon(\"", "icon('", "iconButton(\"", "iconButton('",
        "dataset.icon = \"", "icon: \"", "ib(\"", "icoBtn(\"", "ICONS.",
    ];

    #[test]
    fn icons_parse_without_duplicates() {
        let entries = icon_entries(ICONS_JS);
        assert!(entries.len() >= 140, "only {} icons parsed", entries.len());
        let body = &ICONS_JS[ICONS_JS.find("const ICONS = {").unwrap()..];
        let body = &body[..body.find("\n};").unwrap()];
        for l in body.lines().skip(1) {
            let t = l.trim();
            if t.is_empty() || t.starts_with("//") {
                continue;
            }
            assert!(entries.iter().any(|(n, _)| t.starts_with(&format!("{n}: '"))), "line not an icon: {t}");
        }
        let mut seen = BTreeSet::new();
        for (n, svg) in &entries {
            assert!(seen.insert(n.clone()), "{n} defined twice");
            assert!(svg.starts_with('<') && svg.ends_with('>'), "{n}: not SVG");
            assert!(!svg.contains('\''), "{n}: quote inside");
            assert_eq!(svg.matches('<').count(), svg.matches('>').count(), "{n}: unbalanced tags");
        }
    }

    #[test]
    fn aliases_and_renames_point_at_icons() {
        let u = union();
        let aliases = icon_aliases(ICONS_JS);
        assert!(!aliases.is_empty());
        for (old, new) in aliases {
            assert!(u.contains(&new), "alias {old} → {new}: no such icon");
            assert!(!u.contains(&old), "alias {old} is also an icon");
        }
        let renames = &ICONS_JS[ICONS_JS.find("const ICON_RENAMES").unwrap()..ICONS_JS.find("const ICONS = {").unwrap()];
        for n in after(renames, "name: \"") {
            assert!(u.contains(&n), "rename target {n}: no such icon");
        }
        for n in ["home", "chevron", "book", "download", "printer", "save", "folder", "spark", "gear", "undo", "redo", "search", "cloud", "cloudOff", "panelLeft", "panel", "x"] {
            assert!(u.contains(n), "shared slot icon {n} missing");
        }
    }

    /// Every icon the four apps had, and every name they use, still draws.
    #[test]
    fn covers_every_app() {
        let k = known();
        let mut missing: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut apps = 0;
        for (app, web) in APPS {
            let dir = repo().join(app).join(web);
            if !dir.is_dir() {
                continue;
            }
            apps += 1;
            if let Ok(old) = std::fs::read_to_string(dir.join("icons.js")) {
                for n in icon_names(&old) {
                    if !k.contains(&n) {
                        missing.entry(format!("{app}/icons.js")).or_default().insert(n);
                    }
                }
            }
            for (file, src) in app_sources(&dir) {
                for p in CALLS {
                    for n in after(&src, p) {
                        if !k.contains(&n) && !(p == "ICONS." && n == "ICONS") {
                            missing.entry(format!("{app}/{web}/{file}")).or_default().insert(n);
                        }
                    }
                }
            }
        }
        assert!(apps > 0, "no app folders next to commons");
        assert!(missing.is_empty(), "icons not in commons/ui/icons.js: {missing:?}");
    }

    /// base.css uses theme.css tokens (and its own layout vars) only, no new colours.
    #[test]
    fn base_css_uses_theme_tokens() {
        let theme = include_str!("../../../ui/theme.css");
        let defined: BTreeSet<String> = after(theme, "--").into_iter().chain(["sans", "mono", "r", "top-h", "toast-bottom"].map(String::from)).collect();
        let mut used = BTreeSet::new();
        let mut at = 0;
        while let Some(i) = BASE_CSS[at..].find("var(--") {
            let s = at + i + 6;
            let id: String = BASE_CSS[s..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            used.insert(id);
            at = s;
        }
        let unknown: Vec<_> = used.iter().filter(|u| !defined.contains(*u) && !theme.contains(&format!("--{u}:"))).collect();
        assert!(unknown.is_empty(), "base.css uses tokens theme.css does not define: {unknown:?}");
        // literal colours: only the black shadows / backdrop (#000…)
        for (i, _) in BASE_CSS.match_indices('#') {
            let hex: String = BASE_CSS[i + 1..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if hex.len() >= 3 {
                assert!(hex.starts_with("000"), "literal colour #{hex} in base.css");
            }
        }
        assert!(!BASE_CSS.contains("rgb("), "rgb() in base.css");
    }

    /// The 潤飾 dialog has no palette of its own: theme tokens only, accent text as `--accent-text`.
    #[test]
    fn polish_css_uses_theme_tokens() {
        let theme = include_str!("../../../ui/theme.css");
        let css = &POLISH_JS[POLISH_JS.find("const CSS = `").unwrap()..];
        let css = &css[..css[13..].find('`').unwrap() + 13];
        let mut at = 0;
        while let Some(i) = css[at..].find("var(--") {
            let s = at + i + 6;
            let id: String = css[s..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            assert!(["mono", "r"].contains(&id.as_str()) || theme.contains(&format!("--{id}:")), "polish.js uses --{id}");
            at = s;
        }
        assert!(!css.contains('#') && !css.contains("color: var(--accent)"), "no literal colours in polish.js");
    }

    #[test]
    fn settings_tabs_and_slots() {
        let tabs = &SHELL_JS[SHELL_JS.find("const SHARED_TABS").unwrap()..];
        let tabs = &tabs[..tabs.find("];").unwrap()];
        let labels: Vec<String> = tabs.split("label: \"").skip(1).map(|s| s[..s.find('"').unwrap()].to_string()).collect();
        assert_eq!(labels, ["一般", "外觀", "模型", "同步", "快捷鍵"]);
        assert!(labels.iter().all(|l| l.chars().count() <= 3));
        // right side: notation · export · gear, gear last
        let r = SHELL_JS.find("right: [undo redo]").unwrap();
        let (n, e, g) = (SHELL_JS[r..].find("\"對照表\"").unwrap(), SHELL_JS[r..].find("\"匯出\"").unwrap(), SHELL_JS[r..].find("\"設定 ⌘,\"").unwrap());
        assert!(n < e && e < g);
        assert!(!SHELL_JS.contains("confirm("), "no native confirm");
    }

    /// 一般 → 權限: built from GET /api/permissions, only when the app declared some (an empty
    /// list or no route = no block); labels only, the System Settings button for each.
    #[test]
    fn settings_permissions_block() {
        let tabs = &SHELL_JS[SHELL_JS.find("const SHARED_TABS").unwrap()..];
        let tabs = &tabs[..tabs.find("];").unwrap()];
        assert!(tabs.contains("label: \"一般\", build: buildGeneral"));
        let f = &SHELL_JS[SHELL_JS.find("async function buildPermissions").unwrap()..];
        let f = &f[..f.find("\n  function buildKeys").unwrap()];
        assert!(f.contains("if (!list.length) return;"), "no block without declared permissions");
        assert!(SHELL_JS.contains("r.ok ? (await r.json()).permissions ?? [] : []"), "a 404 means none");
        for s in ["\"權限\"", "\"詢問\"", "\"開啟系統設定\"", "p.status === \"not_determined\"", "p.status !== \"unsupported\""] {
            assert!(f.contains(s), "{s}");
        }
        for (k, v) in [("granted", "已允許"), ("denied", "已拒絕"), ("not_determined", "尚未詢問"), ("unsupported", "不支援")] {
            assert!(SHELL_JS.contains(&format!("{k}: \"{v}\"")), "{k}");
        }
        for path in ["/api/permissions\"", "/api/permissions/request", "/api/permissions/open"] {
            assert!(SHELL_JS.contains(path), "{path}");
        }
        assert!(SHELL_JS.contains("engines, permissions, block"), "LoreShell.permissions for feature code");
        // the 潤飾 microphone points to System Settings, never asks again
        assert!(POLISH_JS.contains("LoreShell.permissions.open(perm)"));
    }

    /// In the Mac app `confirm()` returns a promise, which counts as yes: a meeting was deleted without asking.
    #[test]
    fn no_page_asks_with_the_browsers_own_dialog() {
        fn walk(d: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
                if p.is_dir() {
                    if !["node_modules", "dist", "vendor", "target"].contains(&name.as_str()) { walk(&p, out); }
                } else if [".js", ".ts", ".tsx", ".html"].iter().any(|x| name.ends_with(x)) && !name.contains(".min.") {
                    let text = std::fs::read_to_string(&p).unwrap_or_default();
                    let lines: Vec<&str> = text.lines().collect();
                    for (n, line) in lines.iter().enumerate() {
                        // a fallback for a page without the shell is fine
                        if lines[n.saturating_sub(2)..n].iter().any(|l| l.contains("LoreShell?.ask")) { continue; }
                        let code = line.split("//").next().unwrap_or("").replace("window.", "");
                        let own = ["confirm(", "alert(", "prompt("].iter().any(|w| code.match_indices(w).any(|(i, _)| !code[..i].ends_with(|c: char| c.is_alphanumeric() || "._$".contains(c)) && !code[..i].ends_with("function ")));
                        if own { out.push(format!("{}:{}", p.display(), n + 1)); }
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut found = Vec::new();
        for app in std::fs::read_dir(&root).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("L-")) {
            for d in ["web", "ui"] { walk(&app.path().join(d), &mut found); }
        }
        walk(&root.join("commons/ui"), &mut found);
        assert!(found.is_empty(), "use LoreShell.ask: {found:#?}");
    }

    #[test]
    fn files_are_served() {
        assert_eq!(FILES.len(), 12);
        assert!(RESEARCH_JS.contains("window.LoreResearch") && FILES.iter().any(|(p, _, b)| *p == "/research.js" && *b == RESEARCH_JS));
        assert!(FOCUS_JS.contains("window.LoreFocus") && FOCUS_JS.contains("/api/lore/focus"));
        assert!(FILES.iter().any(|(p, _, b)| *p == "/focus.js" && *b == FOCUS_JS));
        assert!(SELECTION_JS.contains("window.LoreSelection") && SELECTION_JS.contains("/api/lore/selection") && SELECTION_JS.contains("/done"));
        assert!(FILES.iter().any(|(p, _, b)| *p == "/selection.js" && *b == SELECTION_JS));
        assert!(FINDFILE_JS.contains("window.LoreFindFile") && FINDFILE_JS.contains("/api/lore/find"));
        assert!(FILES.iter().all(|(p, _, b)| p.starts_with('/') && !b.is_empty()));
        assert!(SHELL_JS.contains("window.LoreShell") && SHELL_JS.contains("window.LoreLinks"));
        assert!(MAKEDECK_JS.contains("window.LoreMakeDeck") && MAKEDECK_JS.contains("/api/todeck"));
        assert!(CHOICES_JS.contains("window.LoreChoices") && CHOICES_JS.contains("/api/voice/listen") && CHOICES_JS.contains("df-cand"));
        assert!(FILES.iter().any(|(p, _, b)| *p == "/choices.js" && *b == CHOICES_JS));
        assert!(MAKEBOOK_JS.contains("window.LoreMakeBook") && MAKEBOOK_JS.contains("/api/book/setup") && MAKEBOOK_JS.contains("booksetup"));
        assert!(POLISH_JS.contains("window.LorePolish") && POLISH_JS.contains("/api/polish") && POLISH_JS.contains("route(c.api, \"/like\")") && POLISH_JS.contains("/api/voice/listen"));
        // the icons the cards draw
        let u = union();
        assert!(u.contains("deckOutline") && u.contains("bookWrite"));
        for n in ["polish", "thumbUp", "mic", "send", "x"] {
            assert!(u.contains(n), "{n}");
        }
        assert!(SHELL_JS.contains("`bookjob/${enc(p.bookjob)}`, `/?book-job=${enc(p.bookjob)}`"));
        assert!(SHELL_JS.contains("`booksetup/${enc(p.booksetup)}`, `/?book-setup=${enc(p.booksetup)}`"));
    }
}
