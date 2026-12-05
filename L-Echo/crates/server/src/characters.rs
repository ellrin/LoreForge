//! Characters (design §6): `private/LoreEcho/characters/<id>/`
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
//! Ten states ([`STATES`]); a state without its own picture follows [`chain`] (searching →
//! thinking → idle, noting → speaking → idle, waiting → thinking → idle, the rest → idle).
//! A character without `full/` shows its portrait in the open window too. With no character at all the app still talks, as
//! [`Character::builtin`] (no picture: the page shows the app icon).
//!
//! The reading half (the types, [`load`], [`list`], [`pick`], [`avatar`], [`full_body`]) is the shared crate
//! `lore-characters`, so L-Council's "echo" seat reads the same character the same way; it is re-exported
//! here, so every `characters::X` path of this app is unchanged. Editing, creating, importing, exporting,
//! theme songs and saving pictures stay below.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

// What this module has always offered, now defined in lore-characters.
pub use lore_characters::{
    AUDIO_EXTS, AVATAR, BUILTIN, Character, DIR, FIELD_MAX, FILE, FULL, Example, Figure, MAX_CATCHPHRASES, MAX_EXAMPLES, PROFILE_MAX, Profile, STATES, THEME, Theme, VOICE_PITCH, VOICE_RATE, avatar, chain, full_body, list, load, pick,
    valid_id,
};
// What only the editing half below uses.
use lore_characters::{EXTS, File, folder, picture, theme_file, voice_pitch, voice_rate};

/// Largest picture accepted (bytes).
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;

// ── editing: the 人物 tab ────────────────────────────────────────

use std::io::{Read, Write};

/// Everything the 人物 tab edits (persona and profile included).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Detail {
    pub id: String,
    pub name: String,
    pub persona: String,
    pub voice: String,
    pub voice_rate: f64,
    pub voice_pitch: f64,
    pub language: String,
    pub theme: Option<Theme>,
    pub profile: Profile,
    /// How much of 身分與背景 reaches the model (the tab shows the count against it).
    pub background_limit: usize,
}

pub fn detail(app_dir: &Path, id: &str) -> Result<Detail, String> {
    let c = load(app_dir, id)?;
    Ok(Detail { id: c.id, name: c.name, persona: c.persona, voice: c.voice, voice_rate: c.voice_rate, voice_pitch: c.voice_pitch, language: c.language, theme: c.theme, profile: c.profile, background_limit: crate::chat::BACKGROUND_LIMIT })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MetaPatch {
    pub name: Option<String>,
    pub persona: Option<String>,
    pub voice: Option<String>,
    pub voice_rate: Option<f64>,
    pub voice_pitch: Option<f64>,
    pub theme_loop: Option<bool>,
    pub theme_volume: Option<f64>,
    /// The whole 角色設定 (replaces the one there).
    pub profile: Option<Profile>,
}

const PROFILE_KEYS: [&str; 8] = ["background", "speech_style", "catchphrases", "call_user", "relationship", "likes", "dislikes", "examples"];

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Change name / persona / voice in `character.toml` (other keys kept; comments are not).
pub fn save_meta(app_dir: &Path, id: &str, p: &MetaPatch) -> Result<Detail, String> {
    load(app_dir, id)?;
    let path = folder(app_dir, id).join(FILE);
    let mut t: toml::Table = std::fs::read_to_string(&path).map_err(|e| e.to_string())?.parse().map_err(|e| format!("{e}"))?;
    for (key, v) in [("name", &p.name), ("persona", &p.persona), ("voice", &p.voice)] {
        if let Some(v) = v {
            if v.chars().count() > 4000 {
                return Err("文字太長".into());
            }
            t.insert(key.into(), toml::Value::String(v.trim().to_string()));
        }
    }
    if let Some(r) = p.voice_rate {
        t.insert("voice_rate".into(), toml::Value::Float(voice_rate(Some(r))));
    }
    if let Some(r) = p.voice_pitch {
        t.insert("voice_pitch".into(), toml::Value::Float(voice_pitch(Some(r))));
    }
    if let Some(l) = p.theme_loop {
        t.insert("theme_loop".into(), toml::Value::Boolean(l));
    }
    if let Some(v) = p.theme_volume {
        t.insert("theme_volume".into(), toml::Value::Float(Theme::from(None, Some(v)).volume));
    }
    if let Some(pr) = &p.profile {
        let pr = pr.clean()?;
        for k in PROFILE_KEYS {
            t.remove(k);
        }
        // only what is filled in is written (an empty profile leaves no keys)
        if let toml::Value::Table(pt) = toml::Value::try_from(&pr).map_err(|e| e.to_string())? {
            for (k, v) in pt {
                let empty = match &v {
                    toml::Value::String(s) => s.is_empty(),
                    toml::Value::Array(a) => a.is_empty(),
                    _ => false,
                };
                if !empty {
                    t.insert(k, v);
                }
            }
        }
    }
    write_atomic(&path, t.to_string().as_bytes()).map_err(|e| e.to_string())?;
    detail(app_dir, id)
}

/// The format of `bytes` as a file extension, or why it is not a usable picture.
pub fn sniff(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.is_empty() {
        return Err("空的檔案".into());
    }
    if bytes.len() > MAX_IMAGE {
        return Err("圖太大（上限 10 MB）".into());
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("jpg");
    }
    if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok("webp");
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let low = text.to_ascii_lowercase();
        if low.contains("<svg") {
            // shown through <img>, which runs nothing; refused anyway so a direct visit is harmless too
            let handler = low.match_indices(" on").any(|(i, _)| {
                let rest = &low[i + 3..];
                let n = rest.chars().take_while(|c| c.is_ascii_lowercase()).count();
                n > 0 && rest[n..].trim_start().starts_with('=')
            });
            if low.contains("<script") || low.contains("javascript:") || low.contains("<foreignobject") || handler {
                return Err("SVG 裡有程式碼，不能用".into());
            }
            return Ok("svg");
        }
    }
    Err("只收 png、jpg、webp、svg".into())
}

/// The theme song's largest size (bytes).
pub const MAX_AUDIO: usize = 30 * 1024 * 1024;

/// The format of a theme song as a file extension, or why it is not one we take.
pub fn sniff_audio(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.len() < 12 {
        return Err("空的或太短的音樂檔".into());
    }
    if bytes.len() > MAX_AUDIO {
        return Err("音樂檔太大（上限 30 MB）".into());
    }
    let b = bytes;
    if b.starts_with(b"ID3") {
        return Ok("mp3");
    }
    if b[0] == 0xFF && (b[1] & 0xF6) == 0xF0 {
        return Ok("aac"); // ADTS: sync word, layer 00
    }
    if b[0] == 0xFF && (b[1] & 0xE0) == 0xE0 && (b[1] & 0x06) != 0 {
        return Ok("mp3"); // MPEG audio frame sync, layer I–III
    }
    if &b[4..8] == b"ftyp" {
        return Ok("m4a");
    }
    if &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        return Ok("wav");
    }
    if b.starts_with(b"OggS") {
        let head = &b[..b.len().min(128)];
        return Ok(if head.windows(8).any(|w| w == b"OpusHead") { "opus" } else { "ogg" });
    }
    if b.starts_with(b"fLaC") {
        return Ok("flac");
    }
    Err("只收 mp3、m4a、aac、wav、ogg、opus、flac".into())
}

/// The theme song of `id`, if it has one.
pub fn theme(app_dir: &Path, id: &str) -> Option<(PathBuf, &'static str)> {
    if !valid_id(id) {
        return None;
    }
    theme_file(&folder(app_dir, id))
}

/// Put a theme song in place (replacing the one there, whatever its format).
pub fn save_theme(app_dir: &Path, id: &str, bytes: &[u8]) -> Result<(), String> {
    load(app_dir, id)?;
    let ext = sniff_audio(bytes)?;
    let dir = folder(app_dir, id);
    write_atomic(&dir.join(format!("{THEME}.{ext}")), bytes).map_err(|e| e.to_string())?;
    for (other, _) in AUDIO_EXTS {
        if other != ext {
            let _ = std::fs::remove_file(dir.join(format!("{THEME}.{other}")));
        }
    }
    Ok(())
}

pub fn remove_theme(app_dir: &Path, id: &str) -> Result<(), String> {
    load(app_dir, id)?;
    let dir = folder(app_dir, id);
    let mut found = false;
    for (ext, _) in AUDIO_EXTS {
        found |= std::fs::remove_file(dir.join(format!("{THEME}.{ext}"))).is_ok();
    }
    if found { Ok(()) } else { Err("沒有主題曲".into()) }
}

fn check_slot(kind: &str, state: &str) -> Result<(), String> {
    if kind != AVATAR && kind != FULL {
        return Err(format!("不認得「{kind}」"));
    }
    if !STATES.contains(&state) {
        return Err(format!("沒有這個狀態：{state}"));
    }
    Ok(())
}

/// Put a picture into `<kind>/<state>` (replacing the one there, whatever its format).
pub fn save_image(app_dir: &Path, id: &str, kind: &str, state: &str, bytes: &[u8]) -> Result<(), String> {
    check_slot(kind, state)?;
    load(app_dir, id)?;
    let ext = sniff(bytes)?;
    let dir = folder(app_dir, id).join(kind);
    write_atomic(&dir.join(format!("{state}.{ext}")), bytes).map_err(|e| e.to_string())?;
    for (other, _) in EXTS {
        if other != ext {
            let _ = std::fs::remove_file(dir.join(format!("{state}.{other}")));
        }
    }
    Ok(())
}

/// Remove the picture of `<kind>/<state>` (the state then follows its [`chain`]).
pub fn remove_image(app_dir: &Path, id: &str, kind: &str, state: &str) -> Result<(), String> {
    check_slot(kind, state)?;
    load(app_dir, id)?;
    let dir = folder(app_dir, id).join(kind);
    let mut found = false;
    for (ext, _) in EXTS {
        found |= std::fs::remove_file(dir.join(format!("{state}.{ext}"))).is_ok();
    }
    if found { Ok(()) } else { Err("這一格本來就沒有圖".into()) }
}

/// An id for `want` that is not taken: the name itself when it is ASCII and valid, else `char`, `char-2`…
fn free_id(app_dir: &Path, want: &str) -> String {
    let slug: String = want
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { Some(c) } else if c == ' ' { Some('-') } else { None })
        .collect();
    let base = if slug.is_empty() || slug.len() > 40 { "char".to_string() } else { slug };
    let taken = |id: &str| folder(app_dir, id).exists() || id == BUILTIN;
    if !taken(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).unwrap_or(base)
}

fn copy_character(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    std::fs::copy(from.join(FILE), to.join(FILE))?;
    if let Some((p, _)) = theme_file(from) {
        std::fs::copy(&p, to.join(p.file_name().unwrap_or_default()))?;
    }
    for kind in [AVATAR, FULL] {
        let Ok(rd) = std::fs::read_dir(from.join(kind)) else { continue };
        for e in rd.flatten().filter(|e| e.path().is_file()) {
            std::fs::create_dir_all(to.join(kind))?;
            std::fs::copy(e.path(), to.join(kind).join(e.file_name()))?;
        }
    }
    Ok(())
}

/// A new character named `name`: a copy of `template` (a character folder, the public example)
/// when there is one, else only a name and the built-in persona.
pub fn create(app_dir: &Path, template: Option<&Path>, name: &str) -> Result<Detail, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err("名稱要 1–40 字".into());
    }
    let id = free_id(app_dir, name);
    let to = folder(app_dir, &id);
    match template.filter(|t| t.join(FILE).is_file()) {
        Some(t) => copy_character(t, &to).map_err(|e| e.to_string())?,
        None => {
            let mut t = toml::Table::new();
            t.insert("persona".into(), toml::Value::String(Character::builtin().persona));
            write_atomic(&to.join(FILE), t.to_string().as_bytes()).map_err(|e| e.to_string())?;
        }
    }
    save_meta(app_dir, &id, &MetaPatch { name: Some(name.into()), ..Default::default() })
}

/// The first character folder of the public example (`template` for [`create`]).
pub fn example_template(example_app_dir: &Path) -> Option<PathBuf> {
    let c = list(example_app_dir).into_iter().next()?;
    Some(folder(example_app_dir, &c.id))
}

/// The character as a zip: `<id>/character.toml`, `<id>/avatar/…`, `<id>/full/…`, `<id>/theme.<ext>`.
pub fn export(app_dir: &Path, id: &str) -> Result<Vec<u8>, String> {
    load(app_dir, id)?;
    let dir = folder(app_dir, id);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut add = |rel: String, path: &Path| -> Result<(), String> {
        zip.start_file(format!("{id}/{rel}"), opts).map_err(|e| e.to_string())?;
        zip.write_all(&std::fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    };
    add(FILE.into(), &dir.join(FILE))?;
    if let Some((p, _)) = theme_file(&dir) {
        add(p.file_name().and_then(|n| n.to_str()).unwrap_or("theme").to_string(), &p)?;
    }
    for kind in [AVATAR, FULL] {
        for s in STATES {
            if let Some((p, _)) = picture(&dir, kind, s) {
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("png");
                add(format!("{kind}/{s}.{ext}"), &p)?;
            }
        }
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// A zip made by [`export`] (or a zipped character folder) as a new character. Only
/// `character.toml`, `avatar/<state>.<ext>`, `full/<state>.<ext>` and `theme.<ext>` are read,
/// wherever they sit in the zip; nothing existing is overwritten (a taken id gets `-2`, `-3`…).
pub fn import(app_dir: &Path, zip_bytes: &[u8]) -> Result<Detail, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).map_err(|_| "這不是 zip 檔".to_string())?;
    if z.len() > 400 {
        return Err("zip 裡的檔案太多".into());
    }
    let mut toml_text: Option<(String, String)> = None; // (folder name, text)
    let mut pics: Vec<(&'static str, String, Vec<u8>)> = vec![];
    let mut song: Option<Vec<u8>> = None;
    let mut total = 0usize;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().replace('\\', "/");
        let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
        if parts.iter().any(|p| p.starts_with('.') || *p == "__MACOSX") {
            continue;
        }
        if let [.., file] = parts.as_slice()
            && let Some((THEME, ext)) = file.rsplit_once('.')
            && AUDIO_EXTS.iter().any(|(e, _)| *e == ext)
        {
            if f.size() as usize > MAX_AUDIO {
                return Err(format!("{name}：檔案太大"));
            }
            let mut buf = Vec::new();
            f.by_ref().take(MAX_AUDIO as u64 + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
            sniff_audio(&buf).map_err(|e| format!("{name}：{e}"))?;
            song = Some(buf);
            continue;
        }
        // (kind, state) for a picture, None for character.toml
        let slot: Option<Option<(&'static str, String)>> = match parts.as_slice() {
            [.., "character.toml"] => Some(None),
            [.., kind @ ("avatar" | "full"), file] => file
                .rsplit_once('.')
                .filter(|(st, ext)| STATES.contains(st) && EXTS.iter().any(|(e, _)| e == ext))
                .map(|(st, _)| Some((if *kind == AVATAR { AVATAR } else { FULL }, st.to_string()))),
            _ => None,
        };
        let Some(slot) = slot else { continue };
        if f.size() as usize > MAX_IMAGE {
            return Err(format!("{name}：檔案太大"));
        }
        let mut buf = Vec::new();
        f.by_ref().take(MAX_IMAGE as u64 + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        total += buf.len();
        if total > 6 * MAX_IMAGE {
            return Err("zip 太大".into());
        }
        match slot {
            None => {
                if toml_text.is_some() {
                    return Err("zip 裡有不只一個人物".into());
                }
                let folder_name = parts.len().checked_sub(2).map(|i| parts[i]).unwrap_or("").to_string();
                toml_text = Some((folder_name, String::from_utf8(buf).map_err(|_| "character.toml 不是 UTF-8".to_string())?));
            }
            Some((kind, state)) => {
                sniff(&buf).map_err(|e| format!("{name}：{e}"))?;
                pics.push((kind, state, buf));
            }
        }
    }
    let (folder_name, text) = toml_text.ok_or("zip 裡沒有 character.toml")?;
    let parsed: File = toml::from_str(&text).map_err(|e| format!("character.toml 讀不懂：{e}"))?;
    let want = if valid_id(&folder_name) { folder_name } else { parsed.name.clone() };
    let id = free_id(app_dir, &want);
    let result = (|| {
        write_atomic(&folder(app_dir, &id).join(FILE), text.as_bytes()).map_err(|e| e.to_string())?;
        for (kind, state, bytes) in &pics {
            save_image(app_dir, &id, kind, state, bytes)?;
        }
        if let Some(bytes) = &song {
            save_theme(app_dir, &id, bytes)?;
        }
        detail(app_dir, &id)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(folder(app_dir, &id));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_sniffing() {
        let pad = |head: &[u8]| {
            let mut v = head.to_vec();
            v.resize(64, 0);
            v
        };
        assert_eq!(sniff_audio(&pad(b"ID3\x04")), Ok("mp3"));
        assert_eq!(sniff_audio(&pad(&[0xFF, 0xFB, 0x90])), Ok("mp3"));
        assert_eq!(sniff_audio(&pad(&[0xFF, 0xF1, 0x50])), Ok("aac"));
        assert_eq!(sniff_audio(&pad(b"\0\0\0\x20ftypM4A ")), Ok("m4a"));
        assert_eq!(sniff_audio(&pad(b"RIFF\0\0\0\0WAVEfmt ")), Ok("wav"));
        assert_eq!(sniff_audio(&pad(b"OggS\0\x02")), Ok("ogg"));
        let mut opus = pad(b"OggS\0\x02");
        opus[28..36].copy_from_slice(b"OpusHead");
        assert_eq!(sniff_audio(&opus), Ok("opus"));
        assert_eq!(sniff_audio(&pad(b"fLaC")), Ok("flac"));
        assert!(sniff_audio(&pad(b"\x89PNG\r\n\x1a\n")).is_err(), "a picture is not a song");
        assert!(sniff_audio(b"ID3").is_err(), "too short");
        assert!(sniff_audio(&vec![0u8; MAX_AUDIO + 1]).is_err());
    }

    #[test]
    fn saving_a_profile_writes_only_what_is_filled_in() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR).join("x");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "name = \"x\"\nlikes = \"舊的\"\nkeep = 1\n").unwrap();
        let p = Profile { background: "  身世  ".into(), catchphrases: vec!["a".into(), " ".into()], examples: vec![Example { user: "u".into(), reply: "".into() }], ..Default::default() };
        let d = save_meta(tmp.path(), "x", &MetaPatch { profile: Some(p), voice_rate: Some(1.25), ..Default::default() }).unwrap();
        assert_eq!(d.profile.background, "身世");
        assert_eq!(d.profile.catchphrases, vec!["a"]);
        assert!(d.profile.examples.is_empty(), "a half pair is dropped");
        assert_eq!(d.voice_rate, 1.25);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(!text.contains("likes") && !text.contains("speech_style") && text.contains("keep = 1"), "{text}");
        let long = Profile { background: "字".repeat(PROFILE_MAX + 1), ..Default::default() };
        assert!(save_meta(tmp.path(), "x", &MetaPatch { profile: Some(long), ..Default::default() }).is_err());
    }
}
