//! Semantic model tier aliases (`tier:<name>`).
//!
//! Models evolve rapidly, so `tasks.toml` files refer to semantic tiers (such as
//! `tier:fast`, `tier:balanced`, `tier:strong`, `tier:deep`, `tier:fallback-fast`,
//! `tier:fallback-balanced`, `tier:fallback-strong`) rather than hard-coding concrete
//! model ids across every app.
//!
//! Resolution order (highest priority first):
//! 1. Optional runtime override file pointed to by `LORE_MODEL_TIERS` (if set and exists)
//! 2. Optional runtime override file at `<config_dir>/LoreForge/model_tiers.toml` (if exists)
//! 3. Bundled defaults in `commons/crates/lore-llm/model_tiers.toml`

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Prefix for semantic tier references in `tasks.toml` and `RouteOptions`.
pub const PREFIX: &str = "tier:";

/// Optional environment variable pointing to a runtime override TOML file.
pub const ENV_VAR: &str = "LORE_MODEL_TIERS";

/// Default filename inside `<config_dir>/LoreForge/`.
pub const FILE: &str = "model_tiers.toml";

const BUNDLED: &str = include_str!("../model_tiers.toml");

#[derive(Debug, Default, Deserialize)]
struct TierFile {
    #[serde(default)]
    tiers: BTreeMap<String, String>,
    /// The bundled file's tier → Claude alias, for "Claude runs everything".
    #[serde(default)]
    claude: BTreeMap<String, String>,
}

fn parse_toml(s: &str) -> Result<BTreeMap<String, String>, String> {
    let parsed: TierFile = toml::from_str(s).map_err(|e| format!("model_tiers.toml：{e}"))?;
    let mut out = BTreeMap::new();
    for (k, v) in parsed.tiers {
        let k = k.trim().to_string();
        let v = v.trim().to_string();
        if !k.is_empty() && !v.is_empty() {
            out.insert(k, v);
        }
    }
    Ok(out)
}

/// The bundled tier mapping compiled into `lore-llm`.
pub fn bundled() -> BTreeMap<String, String> {
    static CACHE: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    CACHE
        .get_or_init(|| parse_toml(BUNDLED).expect("bundled model_tiers.toml is valid"))
        .clone()
}

/// Every tier on Claude (the bundled `[claude]` table).
pub fn claude() -> BTreeMap<String, String> {
    toml::from_str::<TierFile>(BUNDLED).expect("bundled model_tiers.toml is valid").claude
}

/// Platform-standard user config directory (matches `dirs::config_dir()`).
fn config_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
    }
}

/// `<config_dir>/LoreForge/model_tiers.toml`.
pub fn default_override_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("LoreForge").join(FILE))
}

/// The active runtime override file, if one is configured and exists on disk:
/// 1. `LORE_MODEL_TIERS` env var (if set and file exists)
/// 2. `<config_dir>/LoreForge/model_tiers.toml` (if file exists)
pub fn override_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(ENV_VAR).filter(|v| !v.is_empty()).map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    default_override_path().filter(|p| p.is_file())
}

/// Load bundled tiers overlaid with an optional override file.
/// Missing or unreadable override files are ignored (with a stderr note on parse/read failure).
pub fn load_with_override(override_file: Option<&Path>) -> BTreeMap<String, String> {
    let mut tiers = bundled();
    let Some(path) = override_file.filter(|p| p.is_file()) else {
        return tiers;
    };
    match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|s| parse_toml(&s)) {
        Ok(overrides) => {
            tiers.extend(overrides);
        }
        Err(e) => {
            eprintln!("lore-llm: model_tiers: {}: {e}（已略過覆寫檔，改用內建設定）", path.display());
        }
    }
    tiers
}

/// The active tier map (bundled defaults overlaid with any runtime override file).
pub fn all() -> BTreeMap<String, String> {
    load_with_override(override_path().as_deref())
}

/// Resolve `model_ref` against an explicit tier table (pure helper for tests and callers).
///
/// - If `model_ref` starts with `tier:`, looks up the tier name and returns its concrete ref,
///   or a clear Traditional Chinese error if unknown/empty.
/// - Otherwise returns `model_ref.trim().to_string()`.
pub fn resolve_with_table(model_ref: &str, tiers: &BTreeMap<String, String>) -> Result<String, String> {
    let trimmed = model_ref.trim();
    let Some(rest) = trimmed.strip_prefix(PREFIX) else {
        return Ok(trimmed.to_string());
    };
    let name = rest.trim();
    if name.is_empty() {
        return Err(format!("模型分級「{trimmed}」少了分級名稱"));
    }
    match tiers.get(name).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(target) => Ok(target.to_string()),
        None => {
            let avail = if tiers.is_empty() {
                "無".to_string()
            } else {
                tiers.keys().cloned().collect::<Vec<_>>().join("、")
            };
            Err(format!("不認得的模型分級「{name}」（可用分級：{avail}）"))
        }
    }
}

/// Resolve `model_ref` against the active tier map (`all()`).
///
/// Non-tier refs return immediately without reading override files.
pub fn resolve(model_ref: &str) -> Result<String, String> {
    let trimmed = model_ref.trim();
    if !trimmed.starts_with(PREFIX) {
        return Ok(trimmed.to_string());
    }
    resolve_with_table(trimmed, &all())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_tiers_resolve_expected_defaults() {
        let tiers = bundled();
        let expected = [
            ("tier:fast", "agy:gemini-4-hydrogen-low"),
            ("tier:balanced", "agy:gemini-4-hydrogen-medium"),
            ("tier:strong", "agy:gemini-4-hydrogen-high"),
            ("tier:deep", "agy:gemini-4-neon-medium"),
            ("tier:fallback-fast", "claude:haiku"),
            ("tier:fallback-balanced", "claude:sonnet"),
            ("tier:fallback-strong", "claude:opus"),
        ];
        for (input, want) in expected {
            assert_eq!(resolve_with_table(input, &tiers).unwrap(), want, "{input}");
        }
    }

    #[test]
    fn non_tier_refs_pass_through_unchanged() {
        let tiers = bundled();
        assert_eq!(resolve_with_table("claude:sonnet", &tiers).unwrap(), "claude:sonnet");
        assert_eq!(resolve_with_table("  local:current  ", &tiers).unwrap(), "local:current");
        assert_eq!(resolve_with_table("agy:gemini-4-hydrogen-medium", &tiers).unwrap(), "agy:gemini-4-hydrogen-medium");
        assert_eq!(resolve("claude:opus").unwrap(), "claude:opus");
    }

    #[test]
    fn unknown_or_empty_tier_returns_clear_error() {
        let tiers = bundled();
        let e = resolve_with_table("tier:nonexistent", &tiers).unwrap_err();
        assert!(e.contains("不認得的模型分級") && e.contains("nonexistent") && e.contains("balanced"), "{e}");

        let e = resolve_with_table("tier:", &tiers).unwrap_err();
        assert!(e.contains("少了分級名稱"), "{e}");

        let e = resolve_with_table("tier:   ", &tiers).unwrap_err();
        assert!(e.contains("少了分級名稱"), "{e}");
    }

    #[test]
    fn override_file_overlays_bundled_and_preserves_others() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model_tiers.toml");
        std::fs::write(
            &path,
            "[tiers]\nbalanced = \"agy:gemini-5-pro\"\nexperimental = \"claude:opus\"\n",
        )
        .unwrap();

        let merged = load_with_override(Some(&path));
        assert_eq!(resolve_with_table("tier:balanced", &merged).unwrap(), "agy:gemini-5-pro");
        assert_eq!(resolve_with_table("tier:experimental", &merged).unwrap(), "claude:opus");
        assert_eq!(resolve_with_table("tier:fast", &merged).unwrap(), "agy:gemini-4-hydrogen-low");
        assert_eq!(resolve_with_table("tier:fallback-strong", &merged).unwrap(), "claude:opus");
    }

    #[test]
    fn missing_or_broken_override_falls_back_to_bundled() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.toml");
        assert_eq!(load_with_override(Some(&missing)), bundled());

        let broken = dir.path().join("broken.toml");
        std::fs::write(&broken, "not = [valid toml").unwrap();
        assert_eq!(load_with_override(Some(&broken)), bundled());
    }
}
