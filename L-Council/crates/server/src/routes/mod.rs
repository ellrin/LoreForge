//! The handlers, one file per owner: `shared` (main line), `setup` (package K), `meeting`
//! (package B3). The route table is `crate::api_routes`.

pub mod meeting;
pub mod setup;
pub mod shared;
