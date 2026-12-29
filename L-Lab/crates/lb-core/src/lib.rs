//! L-Lab core domain library: types, deterministic statistics, strict `.lore.json`
//! export matching L-Paper's `record_import`, three-tier privacy-enforced storage,
//! L-Chron direct bridge, and async backend traits + deterministic fakes.

pub mod chron_bridge;
pub mod fake;
pub mod jobs;
pub mod lore_json;
pub mod remote;
pub mod repo_guard;
pub mod stats;
pub mod store;
pub mod traits;
pub mod types;
pub mod upload;

pub use store::{LabStore, StoreError};
pub use types::*;
