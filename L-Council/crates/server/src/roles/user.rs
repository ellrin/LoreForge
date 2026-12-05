//! Package I: 使用者專家: another way to write a paragraph, from L-Paper's 我的風格 rewrite. Nothing is
//! stored anywhere before the author agrees.
//!
//! Frozen: the name [`UserExpert`], [`UserExpert::new`], and `impl lc_core::Stylist for UserExpert`.

use lc_core::Paper;
use std::sync::Arc;

pub struct UserExpert {
    #[allow(dead_code)]
    paper: Arc<dyn Paper>,
}

impl UserExpert {
    pub fn new(paper: Arc<dyn Paper>) -> UserExpert {
        UserExpert { paper }
    }
}
