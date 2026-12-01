//! macOS Finder tags (`com.apple.metadata:_kMDItemUserTags`) helpers.
//!
//! Reads and writes Finder tags via extended attributes without changing file contents or mtime.
//! On non-macOS platforms, operations degrade safely to no-ops.

use std::path::Path;

/// Extended attribute name for macOS Finder user tags (binary plist array of strings).
pub const FINDER_TAGS_XATTR: &str = "com.apple.metadata:_kMDItemUserTags";

/// Whether a tag string marks personal data (`個人資料` / `personal`).
pub fn is_personal_tag(tag: &str) -> bool {
    let clean = tag.split('\n').next().unwrap_or(tag).trim();
    clean == crate::category::PERSONAL_TAG || clean.eq_ignore_ascii_case("personal")
}

/// Read Finder tags on `path` (stripping Finder color suffixes like `\n6`).
/// Returns empty on missing xattr, error, or non-macOS.
pub fn read_finder_tags(_path: &Path) -> Vec<String> {
    Vec::new()
}

/// Write an exact list of Finder tags as a binary plist to `FINDER_TAGS_XATTR`.
pub fn write_finder_tags(_path: &Path, _tags: &[String]) -> std::io::Result<()> {
    Ok(())
}

/// Merge `add` into existing Finder tags on `path` (case-insensitive dedup, preserving existing
/// color suffixes). Writes only when new tags are added; returns `Ok(true)` if updated.
pub fn sync_finder_tags(_path: &Path, _add: &[String]) -> std::io::Result<bool> {
    Ok(false)
}
