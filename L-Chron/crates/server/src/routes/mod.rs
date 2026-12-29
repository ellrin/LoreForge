//! Handlers by area; every one is a plain async fn over [`crate::Shared`].

pub mod bindings;
pub mod entries;
pub mod intake;
pub mod layouts;
pub mod milestones;
pub mod misc;
mod overview;
pub mod projects;
pub mod research;
pub mod series;
pub mod shared;
pub mod sources;

pub use crate::timeline;
