//! Package S2 (docs/word-mode.md §7): a LaTeX twin made from a Word file (the existing word:: conversion).
//! Frozen stub: the routes answer 501 until the package is built.

use super::*;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/docs/{id}/twin", get(super::not_built).post(super::not_built))
}
