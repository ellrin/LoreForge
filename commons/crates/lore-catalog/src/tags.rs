//! macOS Finder tags (`com.apple.metadata:_kMDItemUserTags`) helpers.
//!
//! Reads and writes Finder tags via extended attributes without changing file contents or mtime.
//! On non-macOS platforms, operations degrade safely to no-ops.

use std::collections::HashSet;
use std::path::Path;

/// Extended attribute name for macOS Finder user tags (binary plist array of strings).
pub const FINDER_TAGS_XATTR: &str = "com.apple.metadata:_kMDItemUserTags";

fn base_tag(tag: &str) -> &str {
    tag.split('\n').next().unwrap_or(tag).trim()
}

#[cfg(target_os = "macos")]
fn normalize_raw_tag(tag: &str) -> Option<String> {
    if let Some((name, suffix)) = tag.split_once('\n') {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let suffix = suffix.trim();
        if suffix.is_empty() {
            Some(name.to_string())
        } else {
            Some(format!("{name}\n{suffix}"))
        }
    } else {
        let name = tag.trim();
        if name.is_empty() { None } else { Some(name.to_string()) }
    }
}

/// Whether a tag string marks personal data (`個人資料` / `personal`).
pub fn is_personal_tag(tag: &str) -> bool {
    let clean = base_tag(tag);
    clean == crate::category::PERSONAL_TAG || clean.eq_ignore_ascii_case("personal")
}

#[cfg(target_os = "macos")]
fn read_raw_tags(path: &Path) -> Vec<String> {
    let Ok(Some(bytes)) = xattr::get(path, FINDER_TAGS_XATTR) else {
        return Vec::new();
    };
    plist::from_bytes::<Vec<String>>(&bytes).unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
fn read_raw_tags(_path: &Path) -> Vec<String> {
    Vec::new()
}

/// Read Finder tags on `path` (stripping Finder color suffixes like `\n6`).
/// Returns empty on missing xattr, error, or non-macOS.
pub fn read_finder_tags(path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in read_raw_tags(path) {
        let clean = base_tag(&raw);
        if clean.is_empty() {
            continue;
        }
        if seen.insert(clean.to_lowercase()) {
            out.push(clean.to_string());
        }
    }
    out
}

/// Write an exact list of Finder tags as a binary plist to `FINDER_TAGS_XATTR`.
pub fn write_finder_tags(path: &Path, tags: &[String]) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let mut clean = Vec::new();
        let mut seen = HashSet::new();
        for tag in tags {
            if let Some(norm) = normalize_raw_tag(tag)
                && seen.insert(base_tag(&norm).to_lowercase())
            {
                clean.push(norm);
            }
        }
        let mut buf = Vec::new();
        plist::to_writer_binary(&mut buf, &clean).map_err(std::io::Error::other)?;
        xattr::set(path, FINDER_TAGS_XATTR, &buf)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, tags);
        Ok(())
    }
}

/// Merge `add` into existing Finder tags on `path` (case-insensitive dedup, preserving existing
/// color suffixes). Writes only when new tags are added; returns `Ok(true)` if updated.
pub fn sync_finder_tags(path: &Path, add: &[String]) -> std::io::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        let mut raw = read_raw_tags(path);
        let mut seen: HashSet<String> = raw
            .iter()
            .map(|t| base_tag(t).to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let mut changed = false;
        for tag in add {
            if let Some(norm) = normalize_raw_tag(tag)
                && seen.insert(base_tag(&norm).to_lowercase())
            {
                raw.push(norm);
                changed = true;
            }
        }
        if !changed {
            return Ok(false);
        }
        let mut buf = Vec::new();
        plist::to_writer_binary(&mut buf, &raw).map_err(std::io::Error::other)?;
        xattr::set(path, FINDER_TAGS_XATTR, &buf)?;
        Ok(true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, add);
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_tags_roundtrip_preserves_content_and_mtime() {
        assert!(is_personal_tag("個人資料"));
        assert!(is_personal_tag("個人資料\n6"));
        assert!(is_personal_tag("Personal"));
        assert!(!is_personal_tag("paper"));

        #[cfg(target_os = "macos")]
        {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("sample.txt");
            let content = b"ellrin synthetic note";
            std::fs::write(&path, content).unwrap();
            let sha_before = crate::hash::sha256_file(&path).unwrap().0;
            let mtime_before = std::fs::metadata(&path).unwrap().modified().unwrap();

            std::thread::sleep(std::time::Duration::from_millis(20));

            write_finder_tags(&path, &["工作\n6".to_string()]).unwrap();
            let add = vec!["工作".to_string(), "外傷".to_string(), "個人資料".to_string()];
            assert!(sync_finder_tags(&path, &add).unwrap());
            assert_eq!(read_raw_tags(&path), vec!["工作\n6", "外傷", "個人資料"]);
            assert_eq!(read_finder_tags(&path), vec!["工作", "外傷", "個人資料"]);
            assert!(!sync_finder_tags(&path, &add).unwrap());

            let sha_after = crate::hash::sha256_file(&path).unwrap().0;
            let mtime_after = std::fs::metadata(&path).unwrap().modified().unwrap();
            assert_eq!(sha_after, sha_before);
            assert_eq!(mtime_after, mtime_before);
        }
    }
}
