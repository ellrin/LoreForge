//! Package K: the role files `roles/<id>/role.toml` and their pictures (docs/l-council.md §4).
//!
//! Frozen: the four signatures below.

use crate::types::{Role, Seat};
use std::path::{Path, PathBuf};

/// Every role under `dir` (the `roles/` folder), by id, with `id` and `picture` filled in; and
/// one line per role that could not be read or does not validate (they are left out).
pub fn load(_dir: &Path) -> (Vec<Role>, Vec<String>) {
    (Vec::new(), Vec::new())
}

/// What is wrong with a role, one line each; empty = fine.
pub fn validate(_role: &Role) -> Vec<String> {
    Vec::new()
}

/// The custom picture of a role (`picture.png`, `.jpg`, `.jpeg`, `.webp`), if it has one.
pub fn picture(_dir: &Path, _id: &str) -> Option<PathBuf> {
    None
}

/// The seats of a meeting: one for every role that is not an expert (id = the role's id), and
/// `expert-1`… for each `(name, field)` given, made from the expert role.
pub fn seats(_roles: &[Role], _experts: &[(String, String)]) -> Vec<Seat> {
    Vec::new()
}
