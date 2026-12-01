//! Filing HTTP API (`/api/filing/*`) for L-Shelf's in-app filing confirmation drawer.

use axum::Router;

pub fn router(_shared: crate::Shared) -> Router {
    Router::new()
}
