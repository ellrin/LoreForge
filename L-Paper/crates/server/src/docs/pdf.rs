//! Package S6b (docs/word-mode.md §7): a PDF beside the Word file, printed by headless Chrome from ui/docx/print.html.
//! Frozen stub: the routes answer 501 until the package is built.

use super::*;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/docs/{id}/pdf", post(super::not_built))
}
