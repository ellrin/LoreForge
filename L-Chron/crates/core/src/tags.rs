//! P3 — tag keys and their translation to each Lore system (docs/l-chron.md §12A-1,
//! docs/lore-issues.md A6). Until A6 is fixed in commons, the normalization lives here.
//!
//! key: lowercase; spaces, `_` and `-` runs become one `-`; `/` kept (hierarchy); CJK kept;
//! the facet (`domain:`) kept apart. `Machine_Learning` = `machine learning` = `machine-learning`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `"facet:text"` → `(facet, text)`; bare `"text"` → `("", text)`. Facets are ASCII words
/// (`[a-z0-9_-]+`, any case); `時間:x` or `a b:c` is not a facet, the whole string is the text.
pub fn parse(tag: &str) -> (&str, &str) {
    let t = tag.trim();
    if let Some((f, rest)) = t.split_once(':') {
        let f = f.trim();
        if !f.is_empty() && f.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return (f, rest.trim());
        }
    }
    ("", t)
}

/// The normalized key of a tag's text (facet not included).
pub fn key(text: &str) -> String {
    let lower = text.trim().to_lowercase();
    let mut segs: Vec<String> = Vec::new();
    for seg in lower.split('/') {
        // runs of whitespace, `_` and `-` become one `-`; the ends are trimmed
        let mut s = String::new();
        let mut gap = false;
        for c in seg.chars() {
            if c.is_whitespace() || c == '_' || c == '-' {
                gap = true;
            } else {
                if gap && !s.is_empty() {
                    s.push('-');
                }
                gap = false;
                s.push(c);
            }
        }
        // empty segments (`a/ /b`, `-/-` artefacts) disappear
        if !s.is_empty() {
            segs.push(s);
        }
    }
    segs.join("/")
}

/// Does `key` equal `parent` or sit under it (`deep-learning/cnn` under `deep-learning`)?
pub fn under(key: &str, parent: &str) -> bool {
    !parent.is_empty() && (key == parent || key.strip_prefix(parent).is_some_and(|r| r.starts_with('/')))
}

/// What one Chron tag becomes in each system.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Translated {
    /// L-Brain domain or tag keys (`deep-learning`, `deep-learning/cnn`).
    pub brain: Vec<String>,
    /// L-Shelf topic folder names (`Medical_Image_Segmentation`) and label words.
    pub shelf_topics: Vec<String>,
    pub shelf_labels: Vec<String>,
    /// lore-know `(facet, value)` pairs.
    pub know: Vec<(String, String)>,
}

/// Synonyms: L-Brain `tags.json` labels (`電腦視覺` ↔ `computer-vision`) plus the author's
/// aliases from `chron.toml`.
#[derive(Clone, Debug, Default)]
pub struct Aliases {
    by_key: BTreeMap<String, Vec<String>>,
    /// Original text of a label, by its key (`電腦視覺` → `電腦視覺`, `cnn` → `CNN`).
    labels: BTreeMap<String, String>,
}

fn push_unique(v: &mut Vec<String>, s: &str) {
    if !v.iter().any(|x| x == s) {
        v.push(s.to_string());
    }
}

impl Aliases {
    fn link(&mut self, a: &str, b: &str) {
        if a.is_empty() || b.is_empty() || a == b {
            return;
        }
        push_unique(self.by_key.entry(a.to_string()).or_default(), b);
        push_unique(self.by_key.entry(b.to_string()).or_default(), a);
    }

    /// Read the labels of every L-Brain space's `tags.json` (domains and tags) and add `extra`.
    /// Unreadable files are skipped.
    pub fn load(brain_tags_json: &[std::path::PathBuf], extra: &BTreeMap<String, Vec<String>>) -> Aliases {
        let mut a = Aliases::default();
        for p in brain_tags_json {
            let Some(f) = std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<kb_core::tags::TagsFile>(&b).ok()) else { continue };
            for (k, info) in f.domains.iter().chain(f.tags.iter()) {
                let kk = key(k);
                if let Some(label) = info.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
                    let lk = key(label);
                    a.labels.entry(lk.clone()).or_insert_with(|| label.to_string());
                    a.link(&kk, &lk);
                }
            }
        }
        for (k, list) in extra {
            let kk = key(parse(k).1);
            for s in list {
                let sk = key(parse(s).1);
                a.labels.entry(sk.clone()).or_insert_with(|| parse(s).1.to_string());
                a.link(&kk, &sk);
            }
        }
        a
    }

    /// The key and every key it is a synonym of (the key first, then in stable order).
    pub fn expand(&self, key: &str) -> Vec<String> {
        let mut out = vec![key.to_string()];
        if let Some(v) = self.by_key.get(key) {
            for s in v {
                push_unique(&mut out, s);
            }
        }
        out
    }

    pub fn translate(&self, tag: &str) -> Translated {
        let (facet, text) = parse(tag);
        let k = key(text);
        if k.is_empty() {
            return Translated::default();
        }
        let keys = self.expand(&k);
        let mut t = Translated::default();
        for s in &keys {
            push_unique(&mut t.brain, s);
            if let Some(topic) = shelf_topic(s) {
                push_unique(&mut t.shelf_topics, &topic);
            }
            let know = (if facet.is_empty() { "domain" } else { facet }.to_string(), s.replace('-', " "));
            if !t.know.contains(&know) {
                t.know.push(know);
            }
        }
        push_unique(&mut t.shelf_labels, text.trim());
        for s in keys.iter().filter(|s| **s != k) {
            let label = self.labels.get(s).cloned().unwrap_or_else(|| s.replace('-', " "));
            push_unique(&mut t.shelf_labels, &label);
        }
        t
    }
}

/// `medical-image-segmentation` → `Medical_Image_Segmentation`; `None` for keys with
/// non-ASCII text (folder names are ASCII).
fn shelf_topic(k: &str) -> Option<String> {
    if k.is_empty() || !k.is_ascii() {
        return None;
    }
    let words: Vec<String> = k
        .split(['-', '/'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect();
    Some(words.join("_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_normalizes_three_spellings() {
        let a = key("Machine_Learning");
        assert_eq!(a, "machine-learning");
        assert_eq!(a, key("machine learning"));
        assert_eq!(a, key("machine-learning"));
        assert_eq!(key("  Machine -_ Learning  "), "machine-learning");
    }

    #[test]
    fn key_keeps_cjk_and_hierarchy() {
        assert_eq!(key("電腦視覺"), "電腦視覺");
        assert_eq!(key("Deep Learning / CNN"), "deep-learning/cnn");
        assert_eq!(key("deep-learning/-/cnn"), "deep-learning/cnn");
        assert_eq!(key("深度 學習/卷積"), "深度-學習/卷積");
        assert_eq!(key("-a-"), "a");
    }

    #[test]
    fn parse_facet_only_ascii_word() {
        assert_eq!(parse("domain:x"), ("domain", "x"));
        assert_eq!(parse("Domain: machine learning"), ("Domain", "machine learning"));
        assert_eq!(parse("時間:x"), ("", "時間:x"));
        assert_eq!(parse("two words:x"), ("", "two words:x"));
        assert_eq!(parse("plain"), ("", "plain"));
    }

    #[test]
    fn under_parent_child() {
        assert!(under("deep-learning/cnn", "deep-learning"));
        assert!(under("deep-learning", "deep-learning"));
        assert!(!under("deep-learning-x", "deep-learning"));
        assert!(!under("deep-learning", "deep-learning/cnn"));
        assert!(!under("a", ""));
    }

    #[test]
    fn aliases_from_brain_labels() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("tags.json");
        std::fs::write(
            &p,
            r#"{"version":1,"domains":{"medical-image-analysis":{"label":"醫學影像分析"}},"tags":{"computer-vision":{"label":"電腦視覺"},"deep-learning/cnn":{"label":"CNN"}}}"#,
        )
        .unwrap();
        let missing = d.path().join("nope.json");
        let extra = BTreeMap::from([("computer-vision".to_string(), vec!["CV".to_string()])]);
        let a = Aliases::load(&[p, missing], &extra);
        assert_eq!(a.expand("computer-vision"), vec!["computer-vision", "電腦視覺", "cv"]);
        assert_eq!(a.expand("電腦視覺"), vec!["電腦視覺", "computer-vision"]);
        assert_eq!(a.expand("cnn"), vec!["cnn", "deep-learning/cnn"]);
        assert_eq!(a.expand("unknown"), vec!["unknown"]);
        let t = a.translate("電腦視覺");
        assert!(t.brain.contains(&"computer-vision".to_string()));
        assert_eq!(t.shelf_labels[0], "電腦視覺");
        assert!(t.shelf_labels.contains(&"computer vision".to_string()));
    }

    #[test]
    fn translate_shelf_topic_form() {
        let a = Aliases::default();
        let t = a.translate("Medical Image Segmentation");
        assert_eq!(t.brain, vec!["medical-image-segmentation"]);
        assert_eq!(t.shelf_topics, vec!["Medical_Image_Segmentation"]);
        assert_eq!(t.shelf_labels, vec!["Medical Image Segmentation"]);
        assert_eq!(t.know, vec![("domain".to_string(), "medical image segmentation".to_string())]);
        let t = a.translate("topic:deep-learning/cnn");
        assert_eq!(t.brain, vec!["deep-learning/cnn"]);
        assert_eq!(t.know, vec![("topic".to_string(), "deep learning/cnn".to_string())]);
        assert_eq!(t.shelf_topics, vec!["Deep_Learning_Cnn"]);
        // CJK has no folder form
        assert!(a.translate("外傷").shelf_topics.is_empty());
    }
}
