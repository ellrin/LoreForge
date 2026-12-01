//! Controlled L1 taxonomy and live 3-layer directory tree scanner.

use crate::index::atomic_write;
use crate::{Result, VaultError, META_DIR};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Default L1 categories (Traditional Chinese).
pub const DEFAULT_L1: &[&str] = &[
    "論文",
    "閱讀筆記",
    "簡報",
    "寫書",
    "計畫書",
    "工作文件",
    "隨筆筆記",
];

/// `.lore-vault/taxonomy.toml`: controlled L1 categories and folder naming rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taxonomy {
    /// Allowed L1 top-level category names.
    pub categories: Vec<String>,
    /// Optional alias map (`"paper" => "論文"`, `"notes" => "隨筆筆記"`, ...).
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
}

impl Default for Taxonomy {
    fn default() -> Self {
        let mut aliases = BTreeMap::new();
        for (k, v) in [
            ("paper", "論文"),
            ("papers", "論文"),
            ("學術論文", "論文"),
            ("期刊論文", "論文"),
            ("研究論文", "論文"),
            ("reading", "閱讀筆記"),
            ("reading notes", "閱讀筆記"),
            ("讀書筆記", "閱讀筆記"),
            ("文獻筆記", "閱讀筆記"),
            ("slide", "簡報"),
            ("slides", "簡報"),
            ("presentation", "簡報"),
            ("投影片", "簡報"),
            ("book", "寫書"),
            ("books", "寫書"),
            ("書籍", "寫書"),
            ("proposal", "計畫書"),
            ("grant", "計畫書"),
            ("研究計畫", "計畫書"),
            ("work", "工作文件"),
            ("report", "工作文件"),
            ("報告", "工作文件"),
            ("note", "隨筆筆記"),
            ("notes", "隨筆筆記"),
            ("筆記", "隨筆筆記"),
            ("草稿", "隨筆筆記"),
        ] {
            aliases.insert(k.to_string(), v.to_string());
        }
        Self {
            categories: DEFAULT_L1.iter().map(|s| (*s).to_string()).collect(),
            aliases,
        }
    }
}

fn taxonomy_path(root: &Path) -> PathBuf {
    root.join(META_DIR).join("taxonomy.toml")
}

impl Taxonomy {
    /// Load `.lore-vault/taxonomy.toml` if present, otherwise return `Taxonomy::default()`.
    pub fn load(root: &Path) -> Self {
        let path = taxonomy_path(root);
        match std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| toml::from_str::<Taxonomy>(&raw).ok())
        {
            Some(tax) if !tax.categories.is_empty() => tax,
            _ => Self::default(),
        }
    }

    /// Persist `.lore-vault/taxonomy.toml` atomically.
    pub fn save(&self, root: &Path) -> Result<()> {
        let raw = toml::to_string_pretty(self)
            .map_err(|e| VaultError::Format(format!("序列化 taxonomy.toml 失敗：{e}")))?;
        atomic_write(&taxonomy_path(root), raw.as_bytes())
    }

    /// Resolve a proposed L1 name (exact match, case-insensitive match, or alias) to a canonical L1.
    pub fn resolve_l1(&self, raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }

        if let Some(exact) = self.categories.iter().find(|c| c.as_str() == trimmed) {
            return Some(exact.clone());
        }

        let lower = trimmed.to_lowercase();
        if let Some(ci) = self.categories.iter().find(|c| c.to_lowercase() == lower) {
            return Some(ci.clone());
        }

        let target = self
            .aliases
            .get(trimmed)
            .or_else(|| self.aliases.get(&lower))
            .or_else(|| {
                self.aliases
                    .iter()
                    .find(|(k, _)| k.to_lowercase() == lower)
                    .map(|(_, v)| v)
            })?;

        if let Some(exact) = self.categories.iter().find(|c| c.as_str() == target.as_str()) {
            return Some(exact.clone());
        }
        let target_lower = target.to_lowercase();
        self.categories
            .iter()
            .find(|c| c.to_lowercase() == target_lower)
            .cloned()
    }
}

/// Summary of an existing 3-layer folder (`l1/l2/l3`) inside the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderNode {
    pub l1: String,
    pub l2: String,
    pub l3: String,
    /// Number of tracked/discovered documents inside this L3 folder.
    pub count: usize,
    /// Top tags seen in documents inside this folder (from `VaultIndex`).
    pub top_tags: Vec<String>,
}

/// Snapshot of existing folders in the vault, used to converge new placements onto existing dirs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderTree {
    /// All discovered L1 -> L2 -> L3 folders.
    pub folders: Vec<FolderNode>,
    /// Distinct L2 names grouped by L1.
    pub l2_by_l1: BTreeMap<String, Vec<String>>,
    /// Distinct L3 names grouped by `"L1/L2"`.
    pub l3_by_l1_l2: BTreeMap<String, Vec<String>>,
}

fn child_dirs_skipping_special(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.starts_with('_') {
            continue;
        }
        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
        if is_dir {
            dirs.push((name, entry.path()));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    dirs
}

fn count_visible_children(dir: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| {
            let name = e.file_name();
            let s = name.to_string_lossy();
            !s.starts_with('.')
        })
        .count()
}

/// Scan `<root>` (skipping hidden folders, `_drafts`, `_inbox`) up to 3 levels deep and attach
/// tag frequencies from `index` when provided.
pub fn scan_tree(root: &Path, index: Option<&crate::index::VaultIndex>) -> FolderTree {
    let mut tree = FolderTree::default();
    if !root.is_dir() {
        return tree;
    }

    // Pre-aggregate tag counts per (l1, l2, l3) from index.
    let mut tags_by_folder: HashMap<(&str, &str, &str), HashMap<&str, usize>> = HashMap::new();
    if let Some(idx) = index {
        for entry in &idx.entries {
            if entry.l1.is_empty() || entry.l2.is_empty() || entry.l3.is_empty() {
                continue;
            }
            let bucket = tags_by_folder
                .entry((entry.l1.as_str(), entry.l2.as_str(), entry.l3.as_str()))
                .or_default();
            for tag in &entry.tags {
                let t = tag.trim();
                if !t.is_empty() {
                    *bucket.entry(t).or_insert(0) += 1;
                }
            }
        }
    }

    for (l1, l1_path) in child_dirs_skipping_special(root) {
        let l2_dirs = child_dirs_skipping_special(&l1_path);
        if !l2_dirs.is_empty() {
            let entry = tree.l2_by_l1.entry(l1.clone()).or_default();
            for (l2, _) in &l2_dirs {
                entry.push(l2.clone());
            }
            entry.sort();
            entry.dedup();
        }

        for (l2, l2_path) in l2_dirs {
            let l3_dirs = child_dirs_skipping_special(&l2_path);
            if !l3_dirs.is_empty() {
                let key = format!("{l1}/{l2}");
                let entry = tree.l3_by_l1_l2.entry(key).or_default();
                for (l3, _) in &l3_dirs {
                    entry.push(l3.clone());
                }
                entry.sort();
                entry.dedup();
            }

            for (l3, l3_path) in l3_dirs {
                let count = count_visible_children(&l3_path);
                let top_tags = tags_by_folder
                    .get(&(l1.as_str(), l2.as_str(), l3.as_str()))
                    .map(|counts| {
                        let mut list: Vec<(&str, usize)> =
                            counts.iter().map(|(&k, &v)| (k, v)).collect();
                        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
                        list.into_iter()
                            .take(8)
                            .map(|(t, _)| t.to_string())
                            .collect()
                    })
                    .unwrap_or_default();

                tree.folders.push(FolderNode {
                    l1: l1.clone(),
                    l2: l2.clone(),
                    l3,
                    count,
                    top_tags,
                });
            }
        }
    }

    tree
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{VaultEntry, VaultIndex};
    use crate::Format;

    #[test]
    fn taxonomy_save_load_and_alias_resolution() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Missing file -> defaults
        let def = Taxonomy::load(root);
        assert_eq!(def.categories.len(), DEFAULT_L1.len());
        assert_eq!(def.resolve_l1("論文").as_deref(), Some("論文"));
        assert_eq!(def.resolve_l1("  Paper ").as_deref(), Some("論文"));
        assert_eq!(def.resolve_l1("投影片").as_deref(), Some("簡報"));
        assert_eq!(def.resolve_l1("READING NOTES").as_deref(), Some("閱讀筆記"));
        assert_eq!(def.resolve_l1("不存在分類"), None);

        // Custom taxonomy with an alias pointing to a removed category -> returns None
        let mut custom = Taxonomy::default();
        custom.categories.push("CustomCat".into());
        custom.aliases.insert("ghost".into(), "已刪除分類".into());
        custom.save(root).unwrap();

        let reloaded = Taxonomy::load(root);
        assert_eq!(reloaded.resolve_l1("customcat").as_deref(), Some("CustomCat"));
        assert_eq!(reloaded.resolve_l1("ghost"), None);
    }

    #[test]
    fn scan_tree_collects_3_layers_skips_special_and_ranks_top_tags() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Special dirs that must be skipped
        std::fs::create_dir_all(root.join(".lore-vault/a/b")).unwrap();
        std::fs::create_dir_all(root.join("_drafts/txt/sub")).unwrap();
        std::fs::create_dir_all(root.join("_inbox/x/y")).unwrap();

        // Valid 3-layer folders
        let f1 = root.join("論文/醫學影像/視網膜分割");
        let f2 = root.join("論文/醫學影像/肺部CT");
        let f3 = root.join("簡報/深度學習/擴散模型");
        std::fs::create_dir_all(&f1).unwrap();
        std::fs::create_dir_all(&f2).unwrap();
        std::fs::create_dir_all(&f3).unwrap();
        // Hidden folder inside L1 should be skipped
        std::fs::create_dir_all(root.join("論文/_temp/hidden")).unwrap();

        // Populate f1 with 1 file, 1 subdir (LaTeX package), and 1 hidden file
        std::fs::write(f1.join("doc.docx"), b"docx").unwrap();
        std::fs::create_dir_all(f1.join("paper-pkg")).unwrap();
        std::fs::write(f1.join(".DS_Store"), b"hidden").unwrap();

        // Build index with tags (>8 tags to verify top-8 cap)
        let mut idx = VaultIndex::default();
        idx.upsert(VaultEntry {
            id: "v_1".into(),
            rel_path: "論文/醫學影像/視網膜分割/doc.docx".into(),
            format: Format::Word,
            title: "A".into(),
            l1: "論文".into(),
            l2: "醫學影像".into(),
            l3: "視網膜分割".into(),
            tags: vec![
                "OCT".into(),
                "分割".into(),
                "UNet".into(),
                "t1".into(),
                "t2".into(),
                "t3".into(),
                "t4".into(),
                "t5".into(),
                "t6".into(),
            ],
            pinned: false,
            created_ms: 1,
            updated_ms: 1,
            sha256: None,
        });
        idx.upsert(VaultEntry {
            id: "v_2".into(),
            rel_path: "論文/醫學影像/視網膜分割/paper-pkg".into(),
            format: Format::Latex,
            title: "B".into(),
            l1: "論文".into(),
            l2: "醫學影像".into(),
            l3: "視網膜分割".into(),
            tags: vec!["OCT".into(), "分割".into()],
            pinned: false,
            created_ms: 2,
            updated_ms: 2,
            sha256: None,
        });

        let tree = scan_tree(root, Some(&idx));
        assert_eq!(tree.l2_by_l1.get("論文"), Some(&vec!["醫學影像".to_string()]));
        assert_eq!(tree.l2_by_l1.get("簡報"), Some(&vec!["深度學習".to_string()]));
        assert!(!tree.l2_by_l1.contains_key("_drafts"));
        assert!(!tree.l2_by_l1.contains_key(".lore-vault"));

        assert_eq!(
            tree.l3_by_l1_l2.get("論文/醫學影像"),
            Some(&vec!["肺部CT".to_string(), "視網膜分割".to_string()])
        );

        assert_eq!(tree.folders.len(), 3);
        let seg = tree
            .folders
            .iter()
            .find(|n| n.l3 == "視網膜分割")
            .unwrap();
        assert_eq!(seg.count, 2); // doc.docx + paper-pkg, skipping .DS_Store
        assert_eq!(seg.top_tags.len(), 8);
        // Both OCT and 分割 appear twice; alphabetical tie-break puts "OCT" before "分割"
        assert_eq!(seg.top_tags[0], "OCT");
        assert_eq!(seg.top_tags[1], "分割");
    }
}
