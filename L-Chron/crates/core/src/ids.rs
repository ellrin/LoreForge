//! Prefixed ULIDs (`p_01J…`). FROZEN. Sorting by id sorts by creation time.

pub const PROJECT: &str = "p_";
pub const ENTRY: &str = "e_";
pub const SERIES: &str = "s_";
pub const MILESTONE: &str = "m_";
pub const SOURCE: &str = "src_";
pub const REMINDER: &str = "r_";
pub const LAYOUT: &str = "l_";
pub const INBOX: &str = "i_";
pub const PREVIEW: &str = "q_";

/// A new id with this prefix.
pub fn new(prefix: &str) -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    format!("{prefix}{}", kb_core::id::ulid(ms))
}

/// Ids are file names: only `[A-Za-z0-9_]`, 3–40 characters, a known prefix.
pub fn valid(id: &str) -> bool {
    let known = [PROJECT, ENTRY, SERIES, MILESTONE, SOURCE, REMINDER, LAYOUT, INBOX, PREVIEW].iter().any(|p| id.starts_with(p));
    known && (3..=40).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    #[test]
    fn ids_are_prefixed_valid_and_increasing() {
        let a = super::new(super::ENTRY);
        let b = super::new(super::ENTRY);
        assert!(super::valid(&a) && super::valid(&b));
        assert!(a < b);
        assert!(!super::valid("../x"));
    }
}
