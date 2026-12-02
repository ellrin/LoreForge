//! Tag keys and synonyms (docs/l-chron.md §12A-1).
//!
//! key: lowercase; spaces, `_` and `-` runs become one `-`; `/` kept (hierarchy); CJK kept;
//! the facet (`domain:`) kept apart. `Machine_Learning` = `machine learning` = `machine-learning`.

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

/// Escape `\`, `%` and `_` for a `LIKE ? ESCAPE '\'` pattern (shared by the index and L-Brain queries).
pub(crate) fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// `deep-learning/cnn` is under `deep-learning` (and `deep-learning` is under itself).
pub use kb_core::tags::under;

/// Synonyms: L-Brain `tags.json` labels (`電腦視覺` ↔ `computer-vision`) plus the author's
/// aliases from `chron.toml`.
#[derive(Clone, Debug, Default)]
pub struct Aliases {
    by_key: BTreeMap<String, Vec<String>>,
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
                    a.link(&kk, &key(label));
                }
            }
        }
        for (k, list) in extra {
            let kk = key(parse(k).1);
            for s in list {
                a.link(&kk, &key(parse(s).1));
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
    }
}
