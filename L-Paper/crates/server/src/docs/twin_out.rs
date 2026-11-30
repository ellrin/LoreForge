//! Package S3 (docs/word-mode.md §7): a Word twin made from a paper (the existing export::build_docx).
//! Frozen stub: the routes answer 501 until the package is built.

use super::*;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/twin", get(super::not_built).post(super::not_built))
}
