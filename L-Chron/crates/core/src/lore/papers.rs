//! L-Reader progress per paper: understood ids (`reading.json`) over the paragraph count of
//! `paragraphs.json`, cached per paper by (mtime, size) of both files.

use super::Ratio;
use lore_learn::reader::{Reader, valid_sha};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

type Stamp = Option<(SystemTime, u64)>;

#[derive(Clone, PartialEq)]
struct Key {
    reading: Stamp,
    paragraphs: Stamp,
}

#[derive(Default)]
pub struct Cache {
    map: HashMap<String, (Key, Option<Ratio>)>,
}

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Paragraph count: a `paragraphs` array when present, else the analysed paragraph ids.
fn paragraph_count(p: &Path) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
    let n = v.get("paragraphs").and_then(|x| x.as_array()).map(|a| a.len()).or_else(|| v.get("analyses").and_then(|x| x.as_object()).map(|o| o.len()))?;
    Some(n as u64)
}

impl Cache {
    /// `loads` counts the papers that were really read (tests watch it).
    pub fn ratios(&mut self, r: &Reader, papers: &[String], loads: &AtomicUsize) -> Vec<(String, Ratio)> {
        let mut out = vec![];
        for sha in papers {
            if !valid_sha(sha) {
                continue;
            }
            let dir = r.papers.join(sha);
            let key = Key { reading: stamp(&dir.join("reading.json")), paragraphs: stamp(&dir.join("paragraphs.json")) };
            let ratio = match self.map.get(sha) {
                Some((k, v)) if *k == key => v.clone(),
                _ => {
                    loads.fetch_add(1, Ordering::Relaxed);
                    let v = paragraph_count(&dir.join("paragraphs.json")).filter(|n| *n > 0).map(|total| {
                        let done = (r.understood(sha).len() as u64).min(total);
                        Ratio { done, total }
                    });
                    self.map.insert(sha.clone(), (key, v.clone()));
                    v
                }
            };
            if let Some(v) = ratio {
                out.push((sha.clone(), v));
            }
        }
        out
    }
}
