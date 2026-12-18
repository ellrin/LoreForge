//! The two small files L-Echo keeps in `private/LoreEcho/` (never a conversation):
//!
//! ```toml
//! # state.toml — where the bubble is (written by the app)
//! [window]
//! x = 1600.0          # the bubble's top-left corner, logical pixels; missing = bottom-right
//! y = 940.0
//! expanded = false
//! w = 420.0           # the open window's size (300..1000), missing = 420 × 640
//! h = 640.0
//!
//! # settings.toml — the author's choices (the gear's 一般 tab)
//! character = "echo"
//! shortcut = "Alt+Space"
//! figure_position = "top" # where the character figure stands: "top" (default) | "left" | "right" | "hidden"
//! talk = "hold"       # the mic: "hold" = press and hold to talk, "continuous" = 常駐 (sentence by pause)
//! auto_send = true    # a finished sentence is sent at once (false: it waits for ↵)
//! read_aloud = true   # 朗讀回覆: replies are spoken
//! text_follows = true # 文字跟著聲音: while a reply is read aloud, its line shows as it is spoken
//!
//! [models]            # the header's model menu (missing = 自動 for both)
//! chat = "claude:sonnet"   # the chat's model: "" = 自動, claude:<alias>, local:<catalog id>, agy:<id>
//! polish = ""             # 改寫／翻譯 of a selection, remembered on its own (also agy:<id>)
//! page = ""               # 頁面修改 (a deck's page from L-Slide): "" or claude:<alias> only (the model must see the page)
//! unrestricted = false    # 無審查: the size buttons pick the abliterated variant
//! seen = ["claude:sonnet"]  # the models the menu has shown (the others get the 新 mark)
//! ```
//!
//! Writes are atomic (a temporary file, then a rename); keys this version does not know are
//! kept. A missing or broken file reads as the defaults.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const STATE_FILE: &str = "state.toml";
pub const SETTINGS_FILE: &str = "settings.toml";
pub const DEFAULT_SHORTCUT: &str = "Alt+Space";
/// Positions further out than this are nonsense (a broken file, a bad request).
const MAX_COORD: f64 = 100_000.0;
/// The open window's size limits (logical pixels) and its default. The page lays itself out by
/// the size (`web/styles.css`: under 420 wide the bust stands above the column).
pub const MIN_WIN: f64 = 300.0;
pub const MAX_WIN: f64 = 1000.0;
pub const DEFAULT_WIN_W: f64 = 420.0;
pub const DEFAULT_WIN_H: f64 = 640.0;
pub const DEFAULT_WIN: f64 = 620.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    pub expanded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<f64>,
}

/// A change to the window state; missing fields stay as they are.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowPatch {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub expanded: Option<bool>,
    pub w: Option<f64>,
    pub h: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The character's folder name; `None` = the first one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    /// Shows / hides L-Echo from anywhere ("" = no shortcut).
    pub shortcut: String,
    /// Where the character figure sits in the open window: `top` (default), `left`, `right`, `hidden`.
    pub figure_position: String,
    /// The mic button: [`TALK_HOLD`] (press and hold) or [`TALK_CONTINUOUS`] (常駐).
    pub talk: String,
    /// Send what was said as soon as it is final (else it waits in the input for ↵).
    pub auto_send: bool,
    /// Speak the replies (朗讀回覆).
    pub read_aloud: bool,
    /// 文字跟著聲音: with 朗讀回覆, the line appears as it is spoken (else at once).
    pub text_follows: bool,
    /// The header's model menu: the chat's and the rewrite's choice, each on its own.
    #[serde(skip_serializing_if = "Models::is_default")]
    pub models: Models,
}

/// What the model menu remembers (`[models]`). A choice is a model ref: "" = 自動,
/// `claude:<alias>`, `local:<catalog id>`, and for the rewrite also `agy:<id>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Models {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub chat: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub polish: String,
    /// 頁面修改 (page mode): "" or `claude:<alias>`, nothing else edits a deck's page.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub page: String,
    /// 無審查: a size button picks the abliterated variant of a local model.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unrestricted: bool,
    /// The models the menu has shown once (the others are marked 新).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
}

impl Models {
    fn is_default(&self) -> bool {
        *self == Models::default()
    }
}

/// `{ models: { chat?, polish?, page?, unrestricted?, seen? } }`: what changes.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ModelsPatch {
    pub chat: Option<String>,
    pub polish: Option<String>,
    pub page: Option<String>,
    pub unrestricted: Option<bool>,
    pub seen: Option<Vec<String>>,
}

const MAX_SEEN: usize = 200;

/// A model ref the menu may keep: "" (自動) or `<kind>:<id>` with one of `kinds` (an id as the
/// engines list gives it: no spaces).
pub fn check_model(v: &str, kinds: &[&str]) -> Result<String, String> {
    let v = v.trim();
    if v.is_empty() || v == "auto" {
        return Ok(String::new());
    }
    let ok = v.split_once(':').is_some_and(|(k, id)| kinds.contains(&k) && (1..=100).contains(&id.len()) && id.chars().all(|c| !c.is_whitespace() && !c.is_control()));
    if ok { Ok(v.to_string()) } else { Err(format!("不認得的模型「{v}」")) }
}

pub const TALK_HOLD: &str = "hold";
pub const TALK_CONTINUOUS: &str = "continuous";
pub const FIGURE_TOP: &str = "top";
pub const FIGURE_LEFT: &str = "left";
pub const FIGURE_RIGHT: &str = "right";
pub const FIGURE_HIDDEN: &str = "hidden";

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            character: None,
            shortcut: DEFAULT_SHORTCUT.into(),
            figure_position: FIGURE_TOP.into(),
            talk: TALK_HOLD.into(),
            auto_send: true,
            read_aloud: true,
            text_follows: true,
            models: Models::default(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SettingsPatch {
    pub character: Option<String>,
    pub shortcut: Option<String>,
    pub figure_position: Option<String>,
    pub talk: Option<String>,
    pub auto_send: Option<bool>,
    pub read_aloud: Option<bool>,
    pub text_follows: Option<bool>,
    pub models: Option<ModelsPatch>,
}

fn read_table(path: &Path) -> toml::Table {
    let Ok(s) = std::fs::read_to_string(path) else { return toml::Table::new() };
    s.parse().unwrap_or_else(|e| {
        eprintln!("le-server: {}: {e} (using defaults)", path.display());
        toml::Table::new()
    })
}

fn write_table(path: &Path, t: &toml::Table) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, t.to_string())?;
    std::fs::rename(&tmp, path)
}

/// `t` with `value`'s fields put over it (other keys kept; `None` fields removed).
fn merge<T: Serialize>(t: &mut toml::Table, value: &T, keys: &[&str]) {
    let new = toml::Table::try_from(value).unwrap_or_default();
    for k in keys {
        match new.get(*k) {
            Some(v) => {
                t.insert((*k).into(), v.clone());
            }
            None => {
                t.remove(*k);
            }
        }
    }
}

fn finite(v: f64) -> Result<f64, String> {
    if v.is_finite() && v.abs() <= MAX_COORD { Ok(v) } else { Err(format!("位置不對：{v}")) }
}

/// A window size, kept inside the limits.
fn size(v: f64) -> Result<f64, String> {
    if v.is_finite() { Ok(v.clamp(MIN_WIN, MAX_WIN)) } else { Err(format!("大小不對：{v}")) }
}

impl WindowState {
    /// The open window's size: the saved one inside the limits, else 420 × 640.
    pub fn size(&self) -> (f64, f64) {
        (self.w.unwrap_or(DEFAULT_WIN_W).clamp(MIN_WIN, MAX_WIN), self.h.unwrap_or(DEFAULT_WIN_H).clamp(MIN_WIN, MAX_WIN))
    }

    fn clean(mut self) -> WindowState {
        self.w = self.w.filter(|v| v.is_finite()).map(|v| v.clamp(MIN_WIN, MAX_WIN));
        self.h = self.h.filter(|v| v.is_finite()).map(|v| v.clamp(MIN_WIN, MAX_WIN));
        self.x = self.x.filter(|v| finite(*v).is_ok());
        self.y = self.y.filter(|v| finite(*v).is_ok());
        if self.x.is_none() || self.y.is_none() {
            (self.x, self.y) = (None, None);
        }
        self
    }
}

pub fn window(dir: &Path) -> WindowState {
    let t = read_table(&dir.join(STATE_FILE));
    t.get("window").and_then(|w| w.clone().try_into::<WindowState>().ok()).unwrap_or_default().clean()
}

/// Apply `p` and write `state.toml`; the new state.
pub fn set_window(dir: &Path, p: &WindowPatch) -> Result<WindowState, String> {
    let mut w = window(dir);
    if let Some(x) = p.x {
        w.x = Some(finite(x)?);
    }
    if let Some(y) = p.y {
        w.y = Some(finite(y)?);
    }
    if let Some(e) = p.expanded {
        w.expanded = e;
    }
    if let Some(v) = p.w {
        w.w = Some(size(v)?);
    }
    if let Some(v) = p.h {
        w.h = Some(size(v)?);
    }
    let w = w.clean();
    let path = dir.join(STATE_FILE);
    let mut t = read_table(&path);
    let mut wt = t.get("window").and_then(|v| v.as_table()).cloned().unwrap_or_default();
    merge(&mut wt, &w, &["x", "y", "expanded", "w", "h"]);
    t.insert("window".into(), toml::Value::Table(wt));
    write_table(&path, &t).map_err(|e| format!("無法寫入 {STATE_FILE}：{e}"))?;
    Ok(w)
}

/// 收件 (`[collect]` in settings.toml): where handed-over sentences go and whether they are his own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Collect {
    pub category: String,
    pub own: bool,
}

pub const COLLECT_CATEGORY: &str = "pc.patterns";

impl Default for Collect {
    fn default() -> Collect {
        Collect { category: COLLECT_CATEGORY.into(), own: false }
    }
}

pub fn collect(dir: &Path) -> Collect {
    let t = read_table(&dir.join(SETTINGS_FILE));
    let mut c: Collect = t.get("collect").and_then(|v| v.clone().try_into().ok()).unwrap_or_default();
    if c.category.trim().is_empty() {
        c.category = COLLECT_CATEGORY.into();
    }
    c
}

/// Save the 收件 choices into `[collect]`; every other key of the file (and of the table) is kept.
pub fn set_collect(dir: &Path, category: Option<&str>, own: Option<bool>) -> Result<Collect, String> {
    let mut c = collect(dir);
    if let Some(v) = category {
        let v = v.trim();
        let ok = (1..=60).contains(&v.len()) && v.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'));
        if !ok {
            return Err(format!("不認得的類別「{v}」"));
        }
        c.category = v.to_string();
    }
    if let Some(v) = own {
        c.own = v;
    }
    let path = dir.join(SETTINGS_FILE);
    let mut t = read_table(&path);
    let mut ct = t.get("collect").and_then(|v| v.as_table()).cloned().unwrap_or_default();
    ct.insert("category".into(), toml::Value::String(c.category.clone()));
    ct.insert("own".into(), toml::Value::Boolean(c.own));
    t.insert("collect".into(), toml::Value::Table(ct));
    write_table(&path, &t).map_err(|e| format!("無法寫入 {SETTINGS_FILE}：{e}"))?;
    Ok(c)
}

pub fn settings(dir: &Path) -> Settings {
    let t = read_table(&dir.join(SETTINGS_FILE));
    toml::Value::Table(t).try_into::<Settings>().unwrap_or_default()
}

/// Apply `p` and write `settings.toml`. The shortcut is checked here ([`check_shortcut`]);
/// the character by the caller (it must exist).
pub fn set_settings(dir: &Path, p: &SettingsPatch) -> Result<Settings, String> {
    let mut s = settings(dir);
    if let Some(c) = &p.character {
        s.character = Some(c.trim().to_string()).filter(|c| !c.is_empty());
    }
    if let Some(k) = &p.shortcut {
        s.shortcut = check_shortcut(k)?;
    }
    if let Some(pos) = &p.figure_position {
        if !matches!(pos.as_str(), FIGURE_TOP | FIGURE_LEFT | FIGURE_RIGHT | FIGURE_HIDDEN) {
            return Err(format!("不認得的立繪位置「{pos}」"));
        }
        s.figure_position = pos.clone();
    }
    if let Some(m) = &p.talk {
        if m != TALK_HOLD && m != TALK_CONTINUOUS {
            return Err(format!("不認得的說話方式「{m}」"));
        }
        s.talk = m.clone();
    }
    if let Some(v) = p.auto_send {
        s.auto_send = v;
    }
    if let Some(v) = p.read_aloud {
        s.read_aloud = v;
    }
    if let Some(v) = p.text_follows {
        s.text_follows = v;
    }
    if let Some(m) = &p.models {
        // Google (`agy:`) is a model like the others, for the chat and for the rewrite
        if let Some(v) = &m.chat {
            s.models.chat = check_model(v, &["claude", "local", "agy"])?;
        }
        if let Some(v) = &m.polish {
            s.models.polish = check_model(v, &["claude", "local", "agy"])?;
        }
        // a page of a deck is edited by a model that looks at the rendered page: Claude only
        if let Some(v) = &m.page {
            s.models.page = check_model(v, &["claude"])?;
        }
        if let Some(v) = m.unrestricted {
            s.models.unrestricted = v;
        }
        if let Some(v) = &m.seen {
            let mut seen: Vec<String> = v.iter().filter_map(|x| check_model(x, &["claude", "local", "agy"]).ok()).filter(|x| !x.is_empty()).collect();
            seen.sort();
            seen.dedup();
            seen.truncate(MAX_SEEN);
            s.models.seen = seen;
        }
    }
    let path = dir.join(SETTINGS_FILE);
    let mut t = read_table(&path);
    merge(&mut t, &s, &["character", "shortcut", "figure_position", "talk", "auto_send", "read_aloud", "text_follows", "models"]);
    write_table(&path, &t).map_err(|e| format!("無法寫入 {SETTINGS_FILE}：{e}"))?;
    Ok(s)
}

const MODIFIERS: [&str; 10] = ["alt", "option", "ctrl", "control", "shift", "cmd", "command", "super", "meta", "cmdorctrl"];

/// `Alt+Space`, `CmdOrCtrl+Shift+E`, `F9`…: modifiers joined with `+`, then one key (a
/// letter, a digit, F1–F24 or a named key). Returns it trimmed; "" = no shortcut. The
/// desktop app parses it again with the global-shortcut plugin (it knows the exact list).
pub fn check_shortcut(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    let bad = || format!("快捷鍵的寫法不對：「{s}」（例如 Alt+Space）");
    let parts: Vec<&str> = s.split('+').map(str::trim).collect();
    let (key, mods) = parts.split_last().ok_or_else(bad)?;
    let mut seen = Vec::new();
    for m in mods {
        let m = m.to_ascii_lowercase();
        if !MODIFIERS.contains(&m.as_str()) || seen.contains(&m) {
            return Err(bad());
        }
        seen.push(m);
    }
    let k = key.to_ascii_lowercase();
    let named = ["space", "enter", "tab", "escape", "backquote", "comma", "period", "slash", "semicolon", "quote", "minus", "equal", "up", "down", "left", "right"];
    let fkey = k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n));
    let single = k.len() == 1 && k.chars().all(|c| c.is_ascii_alphanumeric());
    if !(single || fkey || named.contains(&k.as_str())) {
        return Err(bad());
    }
    // a bare letter or space would swallow typing everywhere
    if mods.is_empty() && !fkey {
        return Err(format!("快捷鍵要加上修飾鍵（Alt、Ctrl、Shift、Cmd）：「{s}」"));
    }
    Ok(s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts() {
        for ok in ["Alt+Space", "CmdOrCtrl+Shift+E", "F9", "ctrl+alt+1", ""] {
            assert!(check_shortcut(ok).is_ok(), "{ok}");
        }
        for bad in ["Space", "e", "Alt+", "Alt+Alt+E", "Hyper+E", "Alt+Space+E", "Alt+Home2"] {
            assert!(check_shortcut(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn half_a_position_is_none() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(STATE_FILE), "[window]\nx = 10.0\nexpanded = true\n").unwrap();
        assert_eq!(window(d.path()), WindowState { x: None, y: None, expanded: true, w: None, h: None });
        std::fs::write(d.path().join(STATE_FILE), "not toml [").unwrap();
        assert_eq!(window(d.path()), WindowState::default());
    }

    #[test]
    fn voice_settings() {
        let d = tempfile::tempdir().unwrap();
        let s = settings(d.path());
        assert_eq!((s.talk.as_str(), s.auto_send, s.read_aloud, s.text_follows), (TALK_HOLD, true, true, true), "defaults");
        let s = set_settings(d.path(), &SettingsPatch { talk: Some(TALK_CONTINUOUS.into()), auto_send: Some(false), ..Default::default() }).unwrap();
        assert_eq!((s.talk.as_str(), s.auto_send, s.read_aloud), (TALK_CONTINUOUS, false, true));
        assert_eq!(settings(d.path()), s);
        assert!(set_settings(d.path(), &SettingsPatch { talk: Some("shout".into()), ..Default::default() }).is_err());
        let s = set_settings(d.path(), &SettingsPatch { text_follows: Some(false), ..Default::default() }).unwrap();
        assert!(!s.text_follows && settings(d.path()) == s);
    }

    #[test]
    fn figure_position_setting_defaults_to_top_and_validates() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(settings(d.path()).figure_position, FIGURE_TOP);
        for pos in [FIGURE_LEFT, FIGURE_RIGHT, FIGURE_HIDDEN, FIGURE_TOP] {
            let s = set_settings(d.path(), &SettingsPatch { figure_position: Some(pos.into()), ..Default::default() }).unwrap();
            assert_eq!(s.figure_position, pos);
            assert_eq!(settings(d.path()).figure_position, pos);
        }
        assert!(set_settings(d.path(), &SettingsPatch { figure_position: Some("bottom".into()), ..Default::default() }).is_err());
    }

    #[test]
    fn unknown_keys_are_kept() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(SETTINGS_FILE), "later = 1\n").unwrap();
        set_settings(d.path(), &SettingsPatch { character: Some("echo".into()), ..Default::default() }).unwrap();
        let s = std::fs::read_to_string(d.path().join(SETTINGS_FILE)).unwrap();
        assert!(s.contains("later = 1") && s.contains("character = \"echo\"") && s.contains("Alt+Space"), "{s}");
    }
}
