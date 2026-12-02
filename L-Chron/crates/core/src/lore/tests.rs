//! Synthetic data in temp dirs, built with the real commons APIs. Never `private/`.

use super::*;
use kb_core::index::Index;
use kb_core::progress::{Intervals, Progress};
use serde_json::json;
use std::path::{Path, PathBuf};

const NOW: &str = "2026-11-08T21:10:00+08:00";

fn node(id: &str, title: &str, summary: &str, tags: &[&str], domains: &[&str]) -> kb_core::Node {
    serde_json::from_value(json!({
        "id": id, "kind": "term", "title": title, "summary": summary, "tags": tags, "domains": domains,
        "created_at": NOW, "updated_at": NOW
    }))
    .unwrap()
}

/// `(id, title, summary, tags, known)`; progress for `member` `me` unless `known` is `None`.
type Card<'a> = (&'a str, &'a str, &'a str, &'a [&'a str], Option<bool>);

fn make_index(path: &Path, cards: &[Card]) {
    let ix = Index::open(path).unwrap();
    let now = chrono::DateTime::parse_from_rfc3339(NOW).unwrap();
    let iv = Intervals::default();
    for (id, title, summary, tags, known) in cards {
        ix.upsert_node("main", &node(id, title, summary, tags, &[])).unwrap();
        match known {
            Some(true) => ix.upsert_progress("me", id, &Progress::new_known(now, None, &iv)).unwrap(),
            Some(false) => ix.upsert_progress("me", id, &Progress::new(now, None, &iv)).unwrap(),
            None => {}
        }
    }
}

fn lore_with_index(dir: &Path, cards: &[Card]) -> LocalLore {
    let p = dir.join("index.sqlite");
    make_index(&p, cards);
    LocalLore::from_paths(LorePaths { brain_index: Some(p), member: "me".into(), ..LorePaths::none() })
}

fn q(tags: &[&str]) -> LoreQuery {
    LoreQuery { tags: tags.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}

#[test]
fn brain_ratio_counts_by_tag_with_children() {
    let d = tempfile::tempdir().unwrap();
    let l = lore_with_index(
        d.path(),
        &[
            ("a", "A", "", &["deep-learning"], Some(true)),
            ("b", "B", "", &["deep-learning/cnn"], Some(false)),
            ("c", "C", "", &["deep-learning/cnn"], None),
            ("d", "D", "", &["deep-learning-x"], Some(true)),
            ("e", "E", "", &["other"], Some(true)),
        ],
    );
    assert_eq!(l.brain_ratio(&q(&["domain:Deep Learning"])), Some(Ratio { done: 1, total: 3 }));
    assert_eq!(l.brain_ratio(&q(&["deep_learning/cnn"])), Some(Ratio { done: 0, total: 2 }));
    assert_eq!(l.brain_ratio(&q(&["nothing"])), Some(Ratio { done: 0, total: 0 }));
    // a query that selects nothing is no query
    assert_eq!(l.brain_ratio(&LoreQuery::default()), None);
    // ids join the tags
    let both = LoreQuery { tags: vec!["other".into()], ids: vec!["a".into()], ..Default::default() };
    assert_eq!(l.brain_ratio(&both), Some(Ratio { done: 2, total: 2 }));
}

#[test]
fn brain_ratio_none_without_index() {
    let d = tempfile::tempdir().unwrap();
    let l = LocalLore::from_paths(LorePaths { brain_index: Some(d.path().join("missing.sqlite")), ..LorePaths::none() });
    assert_eq!(l.brain_ratio(&q(&["x"])), None);
    assert_eq!(LocalLore::from_paths(LorePaths::none()).brain_ratio(&q(&["x"])), None);
    // and nothing was created
    assert!(!d.path().join("missing.sqlite").exists());
}

#[test]
fn brain_ratio_uses_aliases() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("index.sqlite");
    make_index(&p, &[("a", "A", "", &["deep-learning"], Some(true)), ("b", "B", "", &["deep-learning/cnn"], Some(false))]);
    let tags = d.path().join("tags.json");
    std::fs::write(&tags, r#"{"version":1,"tags":{"deep-learning":{"label":"深度學習"}}}"#).unwrap();
    let l = LocalLore::from_paths(LorePaths { brain_index: Some(p), member: "me".into(), brain_tags: vec![tags], ..LorePaths::none() });
    assert_eq!(l.brain_ratio(&q(&["深度學習"])), Some(Ratio { done: 1, total: 2 }));
}

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn reader_ratios_cached_until_file_changes() {
    let d = tempfile::tempdir().unwrap();
    let papers = d.path().join("papers");
    let paper = papers.join(SHA);
    std::fs::create_dir_all(&paper).unwrap();
    std::fs::write(paper.join("paragraphs.json"), r#"{"analyses":{"p1":{},"p2":{},"p3":{},"p4":{}}}"#).unwrap();
    std::fs::write(paper.join("reading.json"), r#"{"understood":["p1"]}"#).unwrap();
    let reader = lore_learn::reader::Reader { papers, library: d.path().join("lib") };
    let l = LocalLore::from_paths(LorePaths { reader: Some(reader), ..LorePaths::none() });
    let ask = vec![SHA.to_string(), SHA2.to_string(), "not-a-sha".to_string()];
    // the missing paper and the bad id are left out
    assert_eq!(l.reader_ratios(&ask), Some(vec![(SHA.to_string(), Ratio { done: 1, total: 4 })]));
    let loads_after_first = l.load_counts().0;
    assert_eq!(l.reader_ratios(&ask).unwrap()[0].1, Ratio { done: 1, total: 4 });
    assert_eq!(l.load_counts().0, loads_after_first, "second call came from the cache");
    // reading.json changes (size changes too): recomputed
    std::fs::write(paper.join("reading.json"), r#"{"understood":["p1","p2","p3"]}"#).unwrap();
    assert_eq!(l.reader_ratios(&ask).unwrap()[0].1, Ratio { done: 3, total: 4 });
    assert!(l.load_counts().0 > loads_after_first);
}

fn add_record(cat: &Path, sha: &str, name: &str, path: &str, finder_tags: &[&str]) {
    std::fs::create_dir_all(cat.join("files")).unwrap();
    let rec = json!({
        "sha256": sha, "size": 1, "kind": "pdf", "names": [name],
        "seen_at": [{ "path": path, "first_seen": "2026-01-01", "last_seen": "2026-01-01" }],
        "finder_tags": finder_tags
    });
    std::fs::write(cat.join("files").join(format!("{sha}.json")), rec.to_string()).unwrap();
}

fn catalog_lore(cat: PathBuf) -> LocalLore {
    LocalLore::from_paths(LorePaths { catalog: Some(cat), ..LorePaths::none() })
}

#[test]
fn folder_files_prefix_and_cache_invalidation() {
    let d = tempfile::tempdir().unwrap();
    let cat = d.path().join("cat");
    add_record(&cat, SHA, "a.pdf", "/data/Research/a.pdf", &[]);
    add_record(&cat, SHA2, "b.pdf", "/data/Research2/b.pdf", &[]);
    let l = catalog_lore(cat.clone());
    let got = l.folder_files("/data/Research").unwrap();
    // `Research2` is a different folder, not a prefix match of the text
    assert_eq!(got.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["a.pdf"]);
    assert_eq!(got[0].path, "/data/Research/a.pdf");
    assert_eq!(l.folder_files("/data").unwrap().len(), 2);
    assert_eq!(l.load_counts().1, 1, "records read once");
    // a new record changes the stamp: read again
    let sha3 = "c".repeat(64);
    add_record(&cat, &sha3, "c.pdf", "/data/Research/sub/c.pdf", &[]);
    let got = l.folder_files("/data/Research").unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(l.load_counts().1, 2);
    // no catalog: None
    assert!(LocalLore::from_paths(LorePaths::none()).folder_files("/data").is_none());
}

#[test]
fn tagged_files_matches_topic_and_finder_tags() {
    let d = tempfile::tempdir().unwrap();
    let cat = d.path().join("cat");
    add_record(&cat, SHA, "a.pdf", "/data/Medical_Image_Segmentation/a.pdf", &[]);
    add_record(&cat, SHA2, "b.pdf", "/data/Misc/b.pdf", &["個人資料"]);
    add_record(&cat, &"c".repeat(64), "c.pdf", "/data/Misc/c.pdf", &[]);
    // a later edit gives c a label
    std::fs::create_dir_all(cat.join("edits")).unwrap();
    std::fs::write(cat.join("edits").join(format!("{}.json", "c".repeat(64))), r#"{"topic":"Fuzzy","labels":["模糊系統"]}"#).unwrap();
    let l = catalog_lore(cat);
    let names = |tags: &[&str], limit: usize| {
        let t: Vec<String> = tags.iter().map(|s| s.to_string()).collect();
        l.tagged_files(&t, limit).unwrap().into_iter().map(|f| f.name).collect::<Vec<_>>()
    };
    assert_eq!(names(&["domain:medical image segmentation"], 10), vec!["a.pdf"]);
    assert_eq!(names(&["個人資料"], 10), vec!["b.pdf"]);
    assert_eq!(names(&["模糊系統"], 10), vec!["c.pdf"]);
    assert_eq!(names(&["個人資料", "fuzzy"], 10), vec!["b.pdf", "c.pdf"]);
    assert_eq!(names(&["個人資料", "fuzzy"], 1).len(), 1);
    assert!(names(&["nothing"], 10).is_empty());
}

#[test]
fn suggest_top_k_strict() {
    let d = tempfile::tempdir().unwrap();
    let cards: Vec<(String, String)> = (0..8).map(|i| (format!("n{i}"), format!("Segmentation card {i}"))).collect();
    let tagged = ["vision"];
    let cs: Vec<Card> = cards
        .iter()
        .enumerate()
        .map(|(i, (id, t))| {
            let tags: &[&str] = if i < 5 { &tagged } else { &[] };
            (id.as_str(), t.as_str(), "about segmentation of images", tags, None)
        })
        .collect();
    let l = lore_with_index(d.path(), &cs);
    let got = l.suggest("image segmentation", &["vision".to_string()], 3);
    assert_eq!(got.len(), 3, "never more than k");
    assert!(got.iter().all(|s| s.url.starts_with("lore-kb://node/n") && s.app == "kb"));
    assert!(got.windows(2).all(|w| w[0].score >= w[1].score));
    // tag hits come first
    assert!(got.iter().all(|s| s.title.starts_with("Segmentation card")));
    let ids: Vec<&str> = got.iter().map(|s| s.url.rsplit('/').next().unwrap()).collect();
    assert!(ids.iter().all(|i| ["n0", "n1", "n2", "n3", "n4"].contains(i)), "{ids:?}");
    // text only, no tags
    assert_eq!(l.suggest("segmentation", &[], 20).len(), 8);
    assert!(l.suggest("segmentation", &[], 0).is_empty());
    assert!(l.suggest("zzzzzz", &[], 5).is_empty());
    // record_used on non-know urls is ignored
    l.record_used(&["lore-kb://node/n0".to_string()]);
}

#[test]
fn discover_missing_apps_give_none() {
    let d = tempfile::tempdir().unwrap();
    let home = lore_home::Home::at(d.path());
    let paths = LorePaths::resolve(Some(&home), None);
    assert!(paths.reader.is_none() && paths.hub.is_none() && paths.catalog.is_none());
    let l = LocalLore::from_paths(paths);
    assert_eq!(l.brain_ratio(&q(&["x"])), None);
    assert_eq!(l.reader_ratios(&[SHA.to_string()]), None);
    assert_eq!(l.folder_files("/x"), None);
    assert_eq!(l.tagged_files(&["x".to_string()], 5), None);
    assert!(l.suggest("anything here", &["x".to_string()], 5).is_empty());
    l.record_used(&["lore-know://pc.patterns:x".to_string()]);
    // the same with no home at all
    let l = LocalLore::from_paths(LorePaths::resolve(None, None));
    assert_eq!(l.brain_ratio(&q(&["x"])), None);
    // nothing was created in the fake home
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
}
