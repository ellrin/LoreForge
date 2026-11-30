//! Package S5 (docs/word-mode.md §7): opening a .docx (Word mode) or a .doc (converted beside it).
//! Frozen stub: the routes answer 501 until the package is built.

use super::*;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/docs/open", post(super::not_built))
        .route("/api/docs/convert-doc", post(super::not_built))
}
