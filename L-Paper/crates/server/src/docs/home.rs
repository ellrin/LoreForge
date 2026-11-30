//! Package S4 (docs/word-mode.md §7): Word files among the start screen's cards; Quick Look pictures.
//! Frozen stub: the routes answer 501 until the package is built.

use super::*;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/home/docs/{id}/thumb", get(super::not_built))
}
