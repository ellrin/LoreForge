//! Characters, the reading half: `<app data folder>/characters/<id>/`
//!
//! A character is a folder; every app that shows or voices one reads it through this crate, so the
//! same character has the same name, voice and pictures everywhere. Editing, creating, importing,
//! exporting, theme songs and saving pictures are not here: they stay with the app that owns the data.
//!
//! ```text
//! character.toml   name, persona (the system prompt's personality), language,
//!                  voice (a system voice id, "" = the language's default), voice_rate (1 = normal),
//!                  voice_pitch (1 = the voice's own),
//!                  the profile (角色設定: background, speech_style, catchphrases, call_user,
//!                  relationship, likes, dislikes, [[examples]] user/reply), see [`Profile`],
//!                  theme_loop, theme_volume (the theme song),
//!                  figure_scale, figure_offset_y (how big the full body stands in the open window)
//! avatar/          <state>.png .svg .webp .jpg   (portrait: the bubble, the name tag)
//! full/            the same states, full body (head to feet, transparent background): the open window
//! theme.<ext>      the theme song (mp3 m4a aac wav ogg opus flac), optional
//! ```
//!
//! `app_dir` in [`load`], [`list`], [`pick`], [`avatar`] and [`full_body`] is the folder that holds
//! `characters/` (the app's data folder), not the `characters/` folder itself.
//!
//! Ten states ([`STATES`]); a state without its own picture follows [`chain`] (searching →
//! thinking → idle, noting → speaking → idle, waiting → thinking → idle, the rest → idle).
//! A character without `full/` shows its portrait in the open window too. With no character at all the app still talks, as
//! [`Character::builtin`] (no picture: the page shows the app icon).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DIR: &str = "characters";
pub const FILE: &str = "character.toml";
pub const STATES: [&str; 10] = ["idle", "listening", "thinking", "speaking", "happy", "unsure", "surprised", "waiting", "searching", "noting"];

/// The states to try for `state`, own first, `idle` last (design §6).
pub fn chain(state: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = match state {
        "searching" => vec!["searching", "thinking"],
        "noting" => vec!["noting", "speaking"],
        "waiting" => vec!["waiting", "thinking"],
        other => STATES.iter().copied().filter(|s| *s == other).collect(),
    };
    if v.last() != Some(&"idle") {
        v.push("idle");
    }
    v
}
/// Picture formats, in the order they are looked for.
pub const EXTS: [(&str, &str); 5] = [("svg", "image/svg+xml"), ("png", "image/png"), ("webp", "image/webp"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg")];
/// The portrait folder (bubble) and the full-body folder (open window).
pub const AVATAR: &str = "avatar";
pub const FULL: &str = "full";
/// Id of [`Character::builtin`].
pub const BUILTIN: &str = "default";

/// `character.toml` as it is read. `name` is public so a caller that only has the text can see what
/// the file calls itself (the app's import does); everything else is read through [`load`].
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct File {
    pub name: String,
    persona: String,
    voice: String,
    voice_rate: Option<f64>,
    voice_pitch: Option<f64>,
    language: String,
    figure_scale: Option<f64>,
    figure_offset_y: Option<f64>,
    theme_loop: Option<bool>,
    theme_volume: Option<f64>,
    #[serde(flatten)]
    profile: Profile,
}

/// 角色設定: who the character is, beyond the persona. All optional; an app builds the system prompt
/// from them and example pairs become earlier turns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// 身分與背景 (a story, several lines).
    pub background: String,
    /// 說話風格.
    pub speech_style: String,
    /// 口頭禪, one per entry.
    pub catchphrases: Vec<String>,
    /// 怎麼稱呼你 (what the character calls the user).
    pub call_user: String,
    /// 和你的關係.
    pub relationship: String,
    pub likes: String,
    pub dislikes: String,
    /// 範例對話: a few user line / character line pairs.
    pub examples: Vec<Example>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Example {
    pub user: String,
    pub reply: String,
}

/// What is kept of a profile (longer is refused when saving).
pub const PROFILE_MAX: usize = 4000;
pub const FIELD_MAX: usize = 300;
pub const MAX_CATCHPHRASES: usize = 20;
pub const MAX_EXAMPLES: usize = 8;

impl Profile {
    pub fn is_empty(&self) -> bool {
        *self == Profile::default()
    }

    /// Trimmed, empty entries dropped; an error for what is too long.
    pub fn clean(&self) -> Result<Profile, String> {
        let one = |label: &str, v: &str, max: usize| -> Result<String, String> {
            let t = v.trim();
            if t.chars().count() > max { Err(format!("「{label}」太長（最多 {max} 字）")) } else { Ok(t.to_string()) }
        };
        let catchphrases: Vec<String> = self.catchphrases.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
        if catchphrases.len() > MAX_CATCHPHRASES {
            return Err(format!("口頭禪最多 {MAX_CATCHPHRASES} 個"));
        }
        let mut examples = vec![];
        for e in &self.examples {
            let (u, r) = (one("範例對話", &e.user, FIELD_MAX)?, one("範例對話", &e.reply, FIELD_MAX)?);
            if !u.is_empty() && !r.is_empty() {
                examples.push(Example { user: u, reply: r });
            }
        }
        if examples.len() > MAX_EXAMPLES {
            return Err(format!("範例對話最多 {MAX_EXAMPLES} 組"));
        }
        Ok(Profile {
            background: one("身分與背景", &self.background, PROFILE_MAX)?,
            speech_style: one("說話風格", &self.speech_style, FIELD_MAX)?,
            catchphrases: catchphrases.iter().map(|c| one("口頭禪", c, 60)).collect::<Result<_, _>>()?,
            call_user: one("怎麼稱呼你", &self.call_user, 60)?,
            relationship: one("和你的關係", &self.relationship, FIELD_MAX)?,
            likes: one("喜歡", &self.likes, FIELD_MAX)?,
            dislikes: one("不喜歡", &self.dislikes, FIELD_MAX)?,
            examples,
        })
    }
}

/// The theme song's settings (sent to the page when the character has one).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Theme {
    /// Start again at the end.
    #[serde(rename = "loop")]
    pub repeat: bool,
    /// 0–1.
    pub volume: f64,
}

impl Theme {
    pub const DEFAULT_VOLUME: f64 = 0.5;
    /// From character.toml: missing → default, a volume out of range → clamped.
    pub fn from(repeat: Option<bool>, volume: Option<f64>) -> Theme {
        Theme { repeat: repeat.unwrap_or(true), volume: volume.filter(|v| v.is_finite()).map_or(Theme::DEFAULT_VOLUME, |v| v.clamp(0.0, 1.0)) }
    }
}

/// Speaking speed limits (a multiplier, 1 = normal; lore-voice clamps the same way).
pub const VOICE_RATE: (f64, f64) = (0.5, 2.0);

/// A speed from character.toml: missing or not a number → 1, out of range → clamped.
pub fn voice_rate(v: Option<f64>) -> f64 {
    v.filter(|v| v.is_finite()).map_or(1.0, |v| v.clamp(VOICE_RATE.0, VOICE_RATE.1))
}

/// Pitch limits (a multiplier of the voice's own, 1 = unchanged; lore-voice clamps the same way).
pub const VOICE_PITCH: (f64, f64) = (0.5, 2.0);

/// A pitch from character.toml: missing or not a number → 1, out of range → clamped.
pub fn voice_pitch(v: Option<f64>) -> f64 {
    v.filter(|v| v.is_finite()).map_or(1.0, |v| v.clamp(VOICE_PITCH.0, VOICE_PITCH.1))
}

/// How the full body stands in the open window (a visual-novel sprite): `scale` 1.0 = head
/// to feet fit the window height, more = bigger, the legs run off the window's bottom edge;
/// `offset_y` moves it down by that fraction of the window height (negative = up).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Figure {
    pub scale: f64,
    pub offset_y: f64,
}

impl Default for Figure {
    fn default() -> Figure {
        Figure { scale: 1.0, offset_y: 0.0 }
    }
}

impl Figure {
    pub const SCALE: (f64, f64) = (0.5, 3.0);
    pub const OFFSET_Y: (f64, f64) = (-0.5, 0.5);

    /// From character.toml: missing or not a number → default, out of range → clamped.
    fn from(scale: Option<f64>, offset_y: Option<f64>) -> Figure {
        let pick = |v: Option<f64>, d: f64, (lo, hi): (f64, f64)| v.filter(|v| v.is_finite()).map_or(d, |v| v.clamp(lo, hi));
        Figure { scale: pick(scale, 1.0, Figure::SCALE), offset_y: pick(offset_y, 0.0, Figure::OFFSET_Y) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Character {
    pub id: String,
    pub name: String,
    /// Not sent to the page (it is the system prompt's).
    #[serde(skip)]
    pub persona: String,
    /// A system voice id ("" = the system's voice for `language`).
    pub voice: String,
    /// 1.0 = normal speed.
    pub voice_rate: f64,
    /// 1.0 = the voice's own pitch.
    pub voice_pitch: f64,
    pub language: String,
    /// The theme song's settings, when there is a `theme.<ext>`.
    pub theme: Option<Theme>,
    /// 角色設定 (not sent to the page with the list).
    #[serde(skip)]
    pub profile: Profile,
    /// The states that have their own portrait (`avatar/`).
    pub avatars: Vec<String>,
    /// How the full body stands in the open window.
    pub figure: Figure,
    /// The states that have their own full-body picture (`full/`); empty = no full body
    /// (the open window then shows the portrait).
    pub full: Vec<String>,
}

impl Character {
    /// Used when no character folder can be read.
    pub fn builtin() -> Character {
        Character {
            id: BUILTIN.into(),
            name: "LoreEcho".into(),
            persona: "你是使用者的學習夥伴：安靜、好奇、有耐心。你陪他把想法說清楚，必要時反問一句，幫他找出還不懂的地方。".into(),
            voice: String::new(),
            voice_rate: 1.0,
            voice_pitch: 1.0,
            language: "zh-TW".into(),
            theme: None,
            profile: Profile::default(),
            avatars: vec![],
            figure: Figure::default(),
            full: vec![],
        }
    }
}

/// Folder names that can be a character id (no paths, no dots).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `<app_dir>/characters/<id>`.
pub fn folder(app_dir: &Path, id: &str) -> PathBuf {
    app_dir.join(DIR).join(id)
}

/// `dir/<kind>/<state>.<ext>` (kind = [`AVATAR`] or [`FULL`]), the first format found.
pub fn picture(dir: &Path, kind: &str, state: &str) -> Option<(PathBuf, &'static str)> {
    EXTS.iter().map(|(ext, mime)| (dir.join(kind).join(format!("{state}.{ext}")), *mime)).find(|(p, _)| p.is_file())
}

fn states_with(dir: &Path, kind: &str) -> Vec<String> {
    STATES.iter().filter(|s| picture(dir, kind, s).is_some()).map(|s| s.to_string()).collect()
}

/// Theme song formats: extension and content type.
pub const AUDIO_EXTS: [(&str, &str); 7] = [("mp3", "audio/mpeg"), ("m4a", "audio/mp4"), ("aac", "audio/aac"), ("wav", "audio/wav"), ("ogg", "audio/ogg"), ("opus", "audio/ogg"), ("flac", "audio/flac")];
pub const THEME: &str = "theme";

/// `theme.<ext>` of a character folder: path and content type.
pub fn theme_file(dir: &Path) -> Option<(PathBuf, &'static str)> {
    AUDIO_EXTS.iter().map(|(ext, mime)| (dir.join(format!("{THEME}.{ext}")), *mime)).find(|(p, _)| p.is_file())
}

/// One character, or why it cannot be read.
pub fn load(app_dir: &Path, id: &str) -> Result<Character, String> {
    if !valid_id(id) {
        return Err(format!("人物名稱不對：「{id}」"));
    }
    let dir = folder(app_dir, id);
    let path = dir.join(FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let f: File = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = f.name.trim();
    Ok(Character {
        id: id.into(),
        name: if name.is_empty() { id.into() } else { name.into() },
        persona: f.persona.trim().into(),
        voice: f.voice.trim().into(),
        voice_rate: voice_rate(f.voice_rate),
        voice_pitch: voice_pitch(f.voice_pitch),
        language: Some(f.language.trim()).filter(|l| !l.is_empty()).unwrap_or("zh-TW").into(),
        theme: theme_file(&dir).map(|_| Theme::from(f.theme_loop, f.theme_volume)),
        profile: f.profile,
        avatars: states_with(&dir, AVATAR),
        figure: Figure::from(f.figure_scale, f.figure_offset_y),
        full: states_with(&dir, FULL),
    })
}

/// Every readable character, by id (a broken one is reported on stderr and left out).
pub fn list(app_dir: &Path) -> Vec<Character> {
    let Ok(rd) = std::fs::read_dir(app_dir.join(DIR)) else { return vec![] };
    let mut ids: Vec<String> = rd.flatten().filter(|e| e.path().join(FILE).is_file()).filter_map(|e| e.file_name().into_string().ok()).filter(|id| valid_id(id)).collect();
    ids.sort();
    ids.into_iter()
        .filter_map(|id| match load(app_dir, &id) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("le-server: {e}");
                None
            }
        })
        .collect()
}

/// The character to talk as: `wanted` if it loads, else the first one, else the built-in.
pub fn pick(app_dir: Option<&Path>, wanted: Option<&str>) -> Character {
    let Some(dir) = app_dir else { return Character::builtin() };
    if let Some(id) = wanted.filter(|w| *w != BUILTIN)
        && let Ok(c) = load(dir, id)
    {
        return c;
    }
    list(dir).into_iter().next().unwrap_or_else(Character::builtin)
}

/// The picture for `state` (the next of its [`chain`] when it has none): path and content type. `None` for
/// an unknown state, id or character without pictures.
pub fn avatar(app_dir: &Path, id: &str, state: &str) -> Option<(PathBuf, &'static str)> {
    if !valid_id(id) || !STATES.contains(&state) {
        return None;
    }
    let dir = folder(app_dir, id);
    chain(state).into_iter().find_map(|s| picture(&dir, AVATAR, s))
}

/// The full-body picture for `state`: `full/<state>`, else `full/idle`; a character with no
/// full body at all gets its portrait ([`avatar`]) instead. `None` as for [`avatar`].
pub fn full_body(app_dir: &Path, id: &str, state: &str) -> Option<(PathBuf, &'static str)> {
    if !valid_id(id) || !STATES.contains(&state) {
        return None;
    }
    let dir = folder(app_dir, id);
    chain(state).into_iter().find_map(|s| picture(&dir, FULL, s)).or_else(|| avatar(app_dir, id, state))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(toml: &str) -> Character {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR).join("x");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), toml).unwrap();
        load(tmp.path(), "x").unwrap()
    }

    #[test]
    fn figure_defaults_and_limits() {
        assert_eq!(one("name = \"x\"\n").figure, Figure { scale: 1.0, offset_y: 0.0 });
        assert_eq!(one("figure_scale = 1.35\nfigure_offset_y = -0.1\n").figure, Figure { scale: 1.35, offset_y: -0.1 });
        assert_eq!(one("figure_scale = 2\n").figure.scale, 2.0, "an integer is fine");
        assert_eq!(one("figure_scale = 9.0\nfigure_offset_y = 3.0\n").figure, Figure { scale: 3.0, offset_y: 0.5 });
        assert_eq!(one("figure_scale = 0.1\nfigure_offset_y = -3.0\n").figure, Figure { scale: 0.5, offset_y: -0.5 });
        assert_eq!(one("figure_scale = nan\n").figure.scale, 1.0);
        assert_eq!(Character::builtin().figure, Figure::default());
    }

    #[test]
    fn voice_rate_theme_and_profile_from_the_file() {
        let c = one("voice_rate = 9.0\ntheme_volume = 3.0\nbackground = \"從海邊來\"\ncatchphrases = [\"嗯哼\"]\n[[examples]]\nuser = \"你好\"\nreply = \"嗨\"\n");
        assert_eq!(c.voice_rate, VOICE_RATE.1);
        assert_eq!(c.theme, None, "no theme file, no theme");
        assert_eq!(c.profile.background, "從海邊來");
        assert_eq!(c.profile.catchphrases, vec!["嗯哼"]);
        assert_eq!(c.profile.examples, vec![Example { user: "你好".into(), reply: "嗨".into() }]);
        assert_eq!(one("name = \"x\"\n").voice_rate, 1.0);
    }

    #[test]
    fn a_wrong_type_is_an_error_like_any_other_key() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR).join("x");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "figure_scale = \"big\"\n").unwrap();
        assert!(load(tmp.path(), "x").is_err());
    }

    /// A folder shaped like the public example character (`characters/echo/` with `avatar/` and `full/`),
    /// built in a temp folder.
    #[test]
    fn a_character_and_its_avatar_are_read_from_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder(tmp.path(), "echo");
        std::fs::create_dir_all(dir.join(AVATAR)).unwrap();
        std::fs::create_dir_all(dir.join(FULL)).unwrap();
        std::fs::write(
            dir.join(FILE),
            "name = \"回聲\"\npersona = \"\"\"\n安靜、好奇。\n\"\"\"\nvoice = \"\"\nlanguage = \"zh-TW\"\nfigure_scale = 1.35\nfigure_offset_y = 0.0\n",
        )
        .unwrap();
        for state in ["idle", "thinking", "happy"] {
            std::fs::write(dir.join(AVATAR).join(format!("{state}.svg")), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        }
        std::fs::write(dir.join(AVATAR).join("unsure.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(dir.join(FULL).join("idle.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();

        let c = load(tmp.path(), "echo").unwrap();
        assert_eq!((c.id.as_str(), c.name.as_str()), ("echo", "回聲"));
        assert_eq!(c.persona, "安靜、好奇。");
        assert_eq!((c.voice.as_str(), c.language.as_str()), ("", "zh-TW"));
        assert_eq!((c.voice_rate, c.voice_pitch), (1.0, 1.0));
        assert_eq!(c.figure, Figure { scale: 1.35, offset_y: 0.0 });
        assert_eq!(c.theme, None);
        assert_eq!(c.avatars, vec!["idle", "thinking", "happy", "unsure"], "in the order of STATES");
        assert_eq!(c.full, vec!["idle"]);

        // the picture of its own state, with its content type
        assert_eq!(avatar(tmp.path(), "echo", "happy"), Some((dir.join(AVATAR).join("happy.svg"), "image/svg+xml")));
        assert_eq!(avatar(tmp.path(), "echo", "unsure"), Some((dir.join(AVATAR).join("unsure.png"), "image/png")));
        // a state with none follows its chain: searching → thinking, noting → speaking → idle
        assert_eq!(avatar(tmp.path(), "echo", "searching"), Some((dir.join(AVATAR).join("thinking.svg"), "image/svg+xml")));
        assert_eq!(avatar(tmp.path(), "echo", "noting"), Some((dir.join(AVATAR).join("idle.svg"), "image/svg+xml")));
        // the full body: its own folder first, the portrait only when there is no full body at all
        assert_eq!(full_body(tmp.path(), "echo", "happy"), Some((dir.join(FULL).join("idle.svg"), "image/svg+xml")));
        // an unknown state, a bad id and a missing character have no picture
        assert_eq!(avatar(tmp.path(), "echo", "dancing"), None);
        assert_eq!(avatar(tmp.path(), "../echo", "idle"), None);
        assert_eq!(avatar(tmp.path(), "nobody", "idle"), None);

        // the same character through list and pick; an unknown wish falls back to the first one
        assert_eq!(list(tmp.path()).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["echo"]);
        assert_eq!(pick(Some(tmp.path()), Some("echo")), c);
        assert_eq!(pick(Some(tmp.path()), Some("nobody")).id, "echo");
        assert_eq!(pick(None, Some("echo")).id, BUILTIN);
    }

    #[test]
    fn a_character_without_a_full_body_shows_its_portrait() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder(tmp.path(), "echo");
        std::fs::create_dir_all(dir.join(AVATAR)).unwrap();
        std::fs::write(dir.join(FILE), "name = \"x\"\n").unwrap();
        std::fs::write(dir.join(AVATAR).join("idle.webp"), b"RIFF").unwrap();
        assert_eq!(full_body(tmp.path(), "echo", "speaking"), Some((dir.join(AVATAR).join("idle.webp"), "image/webp")));
        assert!(load(tmp.path(), "echo").unwrap().full.is_empty());
    }

    #[test]
    fn the_state_fallback_chain() {
        assert_eq!(chain("idle"), vec!["idle"]);
        assert_eq!(chain("searching"), vec!["searching", "thinking", "idle"]);
        assert_eq!(chain("noting"), vec!["noting", "speaking", "idle"]);
        assert_eq!(chain("waiting"), vec!["waiting", "thinking", "idle"]);
        assert_eq!(chain("happy"), vec!["happy", "idle"]);
        assert_eq!(chain("nonsense"), vec!["idle"]);
        assert!(valid_id("echo-2_b") && !valid_id("") && !valid_id("a/b") && !valid_id("a.b") && !valid_id(&"x".repeat(65)));
    }
}
