//! Vault root resolution and safety guards (never inside LoreForge or any synced git repo).

use crate::{Result, VaultError, DRAFTS_DIR, LOCAL_ONLY_MARKER};
use lore_home::Home;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// `private/shared/vault.toml`: shared setting for the local Lore vault root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultConfig {
    /// Override root folder (supports leading `~`). None = `~/Documents/Lore`.
    pub root: Option<String>,
    /// Prefix auto-generated filenames with `YYYY-MM-DD_` (default true).
    #[serde(default = "default_true")]
    pub date_prefix: bool,
    /// Minimum character count before a draft auto-organizes on save (default 20).
    #[serde(default = "default_min_chars")]
    pub auto_organize_min_chars: usize,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            root: None,
            date_prefix: default_true(),
            auto_organize_min_chars: default_min_chars(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_min_chars() -> usize {
    20
}

/// Resolve the vault root path:
/// 1. `LORE_VAULT_HOME` environment variable
/// 2. `private/shared/vault.toml` (`root = "..."`)
/// 3. `<documents_dir>/Lore` (fallback `~/Documents/Lore`)
pub fn resolve_root(home: Option<&Home>) -> PathBuf {
    if let Ok(env_root) = std::env::var("LORE_VAULT_HOME") {
        let trimmed = env_root.trim();
        if !trimmed.is_empty() {
            return expand_tilde(trimmed);
        }
    }

    let cfg = load_config(home);
    if let Some(root) = cfg.root.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return expand_tilde(root);
    }

    dirs::document_dir()
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Documents")
        })
        .join("Lore")
}

/// Read `private/shared/vault.toml` (defaults if missing or unreadable).
pub fn load_config(home: Option<&Home>) -> VaultConfig {
    let Some(path) = home.and_then(|h| h.shared_file("vault.toml")) else {
        return VaultConfig::default();
    };
    match std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| toml::from_str::<VaultConfig>(&raw).ok())
    {
        Some(cfg) => cfg,
        None => VaultConfig::default(),
    }
}

/// Expand leading `~` or `~/` to the current user's home directory.
pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Normalize a path by canonicalizing its deepest existing ancestor and lexically resolving
/// remaining components (handling `.` and `..` even when the leaf does not exist yet).
pub(crate) fn canonical_or_lexical(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(path)
    };
    let cleaned = lexical_clean(&abs);

    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = cleaned.as_path();
    loop {
        if let Ok(canon) = std::fs::canonicalize(cur) {
            let mut out = canon;
            for seg in tail.into_iter().rev() {
                out.push(seg);
            }
            return out;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                cur = parent;
            }
            _ => return cleaned,
        }
    }
}

fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !path.is_absolute() {
                    out.push(comp.as_os_str());
                }
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                out.push(comp.as_os_str());
            }
        }
    }
    out
}

fn git_config_for_dir(dir: &Path) -> Option<PathBuf> {
    let dot_git = dir.join(".git");
    if dot_git.is_dir() {
        let cfg = dot_git.join("config");
        if cfg.is_file() {
            return Some(cfg);
        }
    } else if dot_git.is_file() {
        if let Ok(content) = std::fs::read_to_string(&dot_git) {
            for line in content.lines() {
                if let Some(rest) = line.trim().strip_prefix("gitdir:") {
                    let gitdir = rest.trim();
                    let gitdir_path = Path::new(gitdir);
                    let resolved = if gitdir_path.is_absolute() {
                        gitdir_path.to_path_buf()
                    } else {
                        dir.join(gitdir_path)
                    };
                    let cfg = resolved.join("config");
                    if cfg.is_file() {
                        return Some(cfg);
                    }
                }
            }
        }
    }
    None
}

fn is_cloud_sync_path(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('\\', "/");
    s.contains("Mobile Documents/com~apple~CloudDocs") || s.contains("Library/CloudStorage")
}

/// Validate that `root` is safe to use as a local-only Lore vault:
/// - must not be inside `loreforge_root` (if known)
/// - must not be inside a git repository that has any configured remote
/// - must not be inside iCloud Drive (`Mobile Documents/com~apple~CloudDocs`) or `Library/CloudStorage`
pub fn validate_root(root: &Path, loreforge_root: Option<&Path>) -> Result<()> {
    let _ = LOCAL_ONLY_MARKER;
    if root.as_os_str().is_empty() {
        return Err(VaultError::UnsafeRoot("路徑不可為空".into()));
    }

    let norm_root = canonical_or_lexical(root);

    if let Some(lf) = loreforge_root {
        let norm_lf = canonical_or_lexical(lf);
        if norm_root.starts_with(&norm_lf) || lexical_clean(root).starts_with(lexical_clean(lf)) {
            return Err(VaultError::UnsafeRoot(format!(
                "不可設在 LoreForge 專案目錄內（{}）",
                root.display()
            )));
        }
    }

    if is_cloud_sync_path(root) || is_cloud_sync_path(&norm_root) {
        return Err(VaultError::UnsafeRoot(format!(
            "不可設在雲端同步目錄（iCloud / CloudStorage）內（{}）",
            root.display()
        )));
    }

    for ancestor in norm_root.ancestors() {
        if let Some(git_cfg) = git_config_for_dir(ancestor) {
            if let Ok(content) = std::fs::read_to_string(&git_cfg) {
                if content.contains("[remote \"") {
                    return Err(VaultError::UnsafeRoot(format!(
                        "不可設在含有遠端同步設定的 Git 儲存庫內（{}）",
                        ancestor.display()
                    )));
                }
            }
        }
    }

    Ok(())
}

/// Return true if `path` is inside the vault's `_drafts/` directory.
pub fn is_in_drafts(root: &Path, path: &Path) -> bool {
    let norm_drafts = canonical_or_lexical(&root.join(DRAFTS_DIR));
    let norm_path = canonical_or_lexical(path);
    norm_path.starts_with(&norm_drafts)
}

/// Return true if `path` is anywhere inside `root` (handles symlinks / canonicalize).
pub fn is_in_vault(root: &Path, path: &Path) -> bool {
    let norm_root = canonical_or_lexical(root);
    let norm_path = canonical_or_lexical(path);
    norm_path.starts_with(&norm_root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        key: &'static str,
        prev: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, val: Option<&str>) -> Self {
            let prev = std::env::var_os(key);
            // SAFETY: serialized via ENV_LOCK across tests in this module.
            unsafe {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            Self { key, prev }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: serialized via ENV_LOCK across tests in this module.
            unsafe {
                match &self.prev {
                    Some(v) => std::env::set_var(self.key, v),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    #[test]
    fn expand_tilde_handles_home_and_literal() {
        let home = dirs::home_dir().expect("home dir");
        assert_eq!(expand_tilde("~"), home);
        assert_eq!(expand_tilde("~/Documents/Lore"), home.join("Documents/Lore"));
        assert_eq!(expand_tilde("/tmp/custom-lore"), PathBuf::from("/tmp/custom-lore"));
    }

    #[test]
    fn load_config_reads_toml_and_defaults_on_missing_or_invalid() {
        let tmp = tempfile::tempdir().unwrap();
        let home = Home::at(tmp.path());

        // Missing file -> defaults
        let def = load_config(Some(&home));
        assert_eq!(def.root, None);
        assert!(def.date_prefix);
        assert_eq!(def.auto_organize_min_chars, 20);

        // Valid vault.toml
        let shared = tmp.path().join("private/shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(
            shared.join("vault.toml"),
            "root = \"~/MyLore\"\ndate_prefix = false\nauto_organize_min_chars = 42\n",
        )
        .unwrap();
        let loaded = load_config(Some(&home));
        assert_eq!(loaded.root.as_deref(), Some("~/MyLore"));
        assert!(!loaded.date_prefix);
        assert_eq!(loaded.auto_organize_min_chars, 42);

        // Invalid TOML -> defaults
        std::fs::write(shared.join("vault.toml"), "root = [broken").unwrap();
        assert_eq!(load_config(Some(&home)), VaultConfig::default());
    }

    #[test]
    fn resolve_root_precedence_env_then_config_then_default() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let home = Home::at(tmp.path());
        let shared = tmp.path().join("private/shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("vault.toml"), "root = \"/tmp/from-config\"\n").unwrap();

        {
            let _g = EnvGuard::set("LORE_VAULT_HOME", Some("/tmp/from-env"));
            assert_eq!(resolve_root(Some(&home)), PathBuf::from("/tmp/from-env"));
        }
        {
            let _g = EnvGuard::set("LORE_VAULT_HOME", None);
            assert_eq!(resolve_root(Some(&home)), PathBuf::from("/tmp/from-config"));
            assert!(resolve_root(None).ends_with("Lore"));
        }
    }

    #[test]
    fn validate_root_refuses_loreforge_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let lf = tmp.path().join("LoreForge");
        std::fs::create_dir_all(&lf).unwrap();

        let inside = lf.join("vault-here");
        let err = validate_root(&inside, Some(&lf)).unwrap_err();
        assert!(matches!(err, VaultError::UnsafeRoot(_)));

        let outside = tmp.path().join("Lore");
        assert!(validate_root(&outside, Some(&lf)).is_ok());
    }

    #[test]
    fn validate_root_refuses_synced_git_repo_but_allows_local_only_git() {
        let tmp = tempfile::tempdir().unwrap();
        let synced_repo = tmp.path().join("synced");
        std::fs::create_dir_all(synced_repo.join(".git")).unwrap();
        std::fs::write(
            synced_repo.join(".git/config"),
            "[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = git@github.com:u/r.git\n",
        )
        .unwrap();

        let err = validate_root(&synced_repo.join("sub/Lore"), None).unwrap_err();
        assert!(matches!(err, VaultError::UnsafeRoot(_)));

        let local_repo = tmp.path().join("local-only");
        std::fs::create_dir_all(local_repo.join(".git")).unwrap();
        std::fs::write(
            local_repo.join(".git/config"),
            "[core]\n\trepositoryformatversion = 0\n",
        )
        .unwrap();
        assert!(validate_root(&local_repo.join("Lore"), None).is_ok());
    }

    #[test]
    fn validate_root_refuses_icloud_and_cloud_storage() {
        let icloud = Path::new("/Users/tester/Library/Mobile Documents/com~apple~CloudDocs/Lore");
        assert!(matches!(
            validate_root(icloud, None),
            Err(VaultError::UnsafeRoot(_))
        ));

        let gdrive = Path::new("/Users/tester/Library/CloudStorage/GoogleDrive-a@b/My Drive/Lore");
        assert!(matches!(
            validate_root(gdrive, None),
            Err(VaultError::UnsafeRoot(_))
        ));
    }

    #[test]
    fn is_in_vault_and_is_in_drafts_handle_nonexistent_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Lore");
        std::fs::create_dir_all(root.join(DRAFTS_DIR)).unwrap();

        let draft = root.join(DRAFTS_DIR).join("txt/draft-1.txt");
        let filed = root.join("論文/AI/模型/note.txt");
        let outside = tmp.path().join("Other/note.txt");

        assert!(is_in_vault(&root, &draft));
        assert!(is_in_drafts(&root, &draft));

        assert!(is_in_vault(&root, &filed));
        assert!(!is_in_drafts(&root, &filed));

        assert!(!is_in_vault(&root, &outside));
        assert!(!is_in_drafts(&root, &outside));
    }
}
