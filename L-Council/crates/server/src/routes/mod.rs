//! The handlers, one file per owner: `shared` (main line), `setup` (package K), `meeting`
//! (package B3), `files` (package N3: the files a meeting reads). The route table is
//! `crate::api_routes`.

pub mod files;
pub mod meeting;
pub mod setup;
pub mod shared;
pub mod portraits;
pub mod research;
