//! Picture output: a task that draws, routed like any other task.
//!
//! A task opts in with `image = true` in tasks.toml (it must also have `agy = true`, and its
//! `needs` say `image = true`); only `agy:` refs (Google through the Antigravity CLI, whose image
//! tool draws with Gemini's image model) can serve it for now. Every other task refuses
//! ([`RouteError::ImageNotAllowed`]); every non-`agy:` ref is skipped with a reason.
//!
//! ```ignore
//! let r = lore_llm::image::generate(&router, "lc-cover", &ImageRequest::new("a quiet harbour at dawn")).await?;
//! std::fs::write("cover.png", &r.bytes)?;   // r.mime = "image/png"
//! ```
//!
//! How the picture comes back is in [`crate::agy::Agy::generate_image`] (an empty temp folder,
//! the prompt asks for `out.png`, new image files are collected afterwards). **Not tested on
//! real hardware**: the flags are in `agy::IMAGE_*` constants and need a real-Mac check.

use crate::error::LlmError;
use crate::router::{ProviderFactory, RouteError, RouteOptions, Router};
use crate::types::Image;
use std::time::Duration;

/// Biggest picture accepted from the CLI (bytes).
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// How long one drawing call may take.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(180);

/// One drawing call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageRequest {
    /// Standing instructions (style, size, what never to draw), written in front of the prompt.
    pub system: String,
    /// What to draw.
    pub prompt: String,
    /// Pictures to look at or edit; copied into the call's temp folder (`img1.png`, …).
    pub references: Vec<Image>,
    /// Overrides [`DEFAULT_TIMEOUT`] for this call.
    pub timeout: Option<Duration>,
}

impl ImageRequest {
    pub fn new(prompt: impl Into<String>) -> ImageRequest {
        ImageRequest { prompt: prompt.into(), ..Default::default() }
    }
    pub fn system(mut self, s: impl Into<String>) -> Self {
        self.system = s.into();
        self
    }
    pub fn reference(mut self, img: Image) -> Self {
        self.references.push(img);
        self
    }
    pub fn timeout(mut self, t: Duration) -> Self {
        self.timeout = Some(t);
        self
    }
}

/// The picture that came back.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageResult {
    pub bytes: Vec<u8>,
    /// `image/png`, `image/jpeg` or `image/webp`.
    pub mime: String,
    /// The provider id that drew it, e.g. `agy:some-model`.
    pub provider: String,
    /// What the model said besides (may be empty).
    pub text: String,
}

/// Why a drawing call failed: no engine for the task, or the engine's own error.
#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("{0}")]
    Route(#[from] RouteError),
    #[error("{0}")]
    Llm(#[from] LlmError),
}

/// Draw with the engine `task` routes to (its `agy:` candidates).
pub async fn generate<F: ProviderFactory>(router: &Router<F>, task: &str, req: &ImageRequest) -> Result<ImageResult, ImageError> {
    generate_with(router, task, &RouteOptions::default(), req).await
}

/// [`generate`] with per-call routing choices.
pub async fn generate_with<F: ProviderFactory>(router: &Router<F>, task: &str, opts: &RouteOptions, req: &ImageRequest) -> Result<ImageResult, ImageError> {
    let route = router.image_provider_for(task, opts).await?;
    Ok(route.provider.generate_image(req).await?)
}

/// The extension of an image file name, as a media type (`None` = not a picture we take).
pub fn mime_of_name(name: &str) -> Option<&'static str> {
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agy::{self, Agy, fake};
    use crate::provider::LlmProvider;
    use crate::router::{RouteError, StandardFactory, TaskTable};
    use std::path::Path;

    const TASKS: &str = "[task.draw]\nlabel = \"畫圖\"\ndefault = \"agy:m-1\"\nagy = true\nimage = true\nneeds = { image = true }\n\
        [task.draw-claude]\ndefault = \"claude:sonnet\"\nagy = true\nimage = true\nneeds = { image = true }\n\
        [task.plain]\ndefault = \"claude:sonnet\"\n\
        [task.text]\ndefault = \"agy:m-1\"\nagy = true\n";

    fn router(dir: &Path) -> Router<StandardFactory> {
        let mut f = StandardFactory::new(crate::Catalog::bundled());
        f.agy_bin = Some(fake::write(dir));
        Router::new(TaskTable::parse(TASKS).unwrap(), f).with_settings(crate::shared::EngineSettings::default())
    }

    fn drop_files(dir: &Path, lines: &str) {
        std::fs::write(dir.join("drop-files.txt"), lines).unwrap();
    }

    fn agy_at(dir: &Path) -> Agy {
        let mut p = Agy::new("m-1");
        p.bin = Some(fake::write(dir));
        p
    }

    #[tokio::test]
    async fn image_task_requires_opt_in() {
        let d = tempfile::tempdir().unwrap();
        let r = router(d.path());
        for task in ["plain", "text"] {
            let e = generate(&r, task, &ImageRequest::new("a cat")).await.unwrap_err();
            assert!(matches!(e, ImageError::Route(RouteError::ImageNotAllowed { .. })), "{task}: {e}");
        }
        assert_eq!(generate(&r, "plain", &ImageRequest::new("x")).await.unwrap_err().to_string(), "「plain」不能產生圖片");
        // the TOML rules
        assert!(TaskTable::parse("[task.x]\ndefault = \"agy:m\"\nimage = true\n").is_err(), "image needs agy");
        assert!(TaskTable::parse("[task.x]\ndefault = \"agy:m\"\nagy = true\nneeds = { image = true }\n").is_err(), "needs.image needs image");
        // the text path never serves a picture task
        assert!(r.provider_for("draw").await.is_err());
        // a picture task whose refs are not agy: skipped with a reason, nothing drawn
        let e = generate(&r, "draw-claude", &ImageRequest::new("x")).await.unwrap_err();
        assert!(e.to_string().contains("能畫圖"), "{e}");
        // the opted-in task draws
        drop_files(d.path(), "out.png 10\n");
        assert_eq!(generate(&r, "draw", &ImageRequest::new("a cat")).await.unwrap().provider, "agy:m-1");
        // a text-only provider refuses by itself
        let m = crate::MockProvider::new(vec!["x".into()]);
        assert!(matches!(m.generate_image(&ImageRequest::new("x")).await, Err(LlmError::Unsupported(..))));
    }

    #[tokio::test]
    async fn image_generate_collects_png_from_temp_dir() {
        let d = tempfile::tempdir().unwrap();
        // out.png wins over a bigger jpg; notes are not pictures
        drop_files(d.path(), "other.jpg 500\nout.png 100\nnote.txt 9\n");
        let r = agy_at(d.path()).generate_image(&ImageRequest::new("a harbour").system("flat style")).await.unwrap();
        assert_eq!((r.mime.as_str(), r.bytes.len(), r.provider.as_str(), r.text.as_str()), ("image/png", 106, "agy:m-1", "OK\n"));
        assert!(r.bytes.starts_with(b"\x89PNG"));
        let args = std::fs::read_to_string(d.path().join("last-args")).unwrap();
        assert!(args.contains("a harbour") && args.contains("flat style") && args.contains(agy::IMAGE_OUT_NAME), "{args}");
        assert!(args.lines().collect::<Vec<_>>().windows(2).any(|w| w[0] == "--mode" && w[1] == agy::IMAGE_MODE), "{args}");
        assert_eq!(std::fs::read_to_string(d.path().join("cwd-entries")).unwrap().trim(), "0", "an empty folder");
        // no out.png: the largest picture, by its own type
        drop_files(d.path(), "a.png 10\nb.webp 300\nc.jpeg 20\n");
        let r = agy_at(d.path()).generate_image(&ImageRequest::new("x")).await.unwrap();
        assert_eq!((r.mime.as_str(), r.bytes.len()), ("image/webp", 306));
        // a reference picture is copied in, named in the prompt, and never returned as the result
        drop_files(d.path(), "out.png 10\n");
        let req = ImageRequest::new("edit it").reference(Image::from_bytes("image/png", b"ref"));
        let r = agy_at(d.path()).generate_image(&req).await.unwrap();
        assert_eq!(r.bytes.len(), 16);
        assert!(std::fs::read_to_string(d.path().join("last-args")).unwrap().contains("./img1.png"));
        assert_eq!(std::fs::read_to_string(d.path().join("cwd-list")).unwrap().trim(), "img1.png 3");
    }

    #[tokio::test]
    async fn image_generate_errors_without_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("reply.json"), r#"{"status":"SUCCESS","response":"I cannot draw that.","denied_actions":[{"action":"write_file"}]}"#).unwrap();
        let e = agy_at(d.path()).generate_image(&ImageRequest::new("x")).await.unwrap_err().to_string();
        assert!(e.contains("沒有產生圖片檔") && e.contains("I cannot draw that."), "{e}");
        drop_files(d.path(), "note.txt 5\n");
        assert!(agy_at(d.path()).generate_image(&ImageRequest::new("x")).await.is_err());
        // a failing CLI reply is its own error
        std::fs::write(d.path().join("reply.json"), r#"{"status":"ERROR","response":"quota"}"#).unwrap();
        assert!(agy_at(d.path()).generate_image(&ImageRequest::new("x")).await.unwrap_err().to_string().contains("quota"));
    }

    #[tokio::test]
    async fn image_size_cap() {
        assert_eq!(MAX_IMAGE_BYTES, 20 * 1024 * 1024);
        assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(180));
        assert_eq!(Agy::new("m").max_image_bytes, MAX_IMAGE_BYTES);
        assert_eq!(Agy::new("m").image_timeout, DEFAULT_TIMEOUT);
        let d = tempfile::tempdir().unwrap();
        let mut p = agy_at(d.path());
        p.max_image_bytes = 1024 * 1024; // the same rule, a size the test can write
        drop_files(d.path(), "out.png 1048570\n");
        assert!(p.generate_image(&ImageRequest::new("x")).await.is_ok(), "just under the cap");
        drop_files(d.path(), "out.png 1048576\n");
        let e = p.generate_image(&ImageRequest::new("x")).await.unwrap_err().to_string();
        assert!(e.contains("上限") && e.contains("1 MB"), "{e}");
        // a smaller picture next to the too big one is still returned
        drop_files(d.path(), "out.png 2000000\nsmall.jpg 40\n");
        assert_eq!(p.generate_image(&ImageRequest::new("x")).await.unwrap().mime, "image/jpeg");
    }

    #[tokio::test]
    async fn image_temp_dir_removed() {
        let d = tempfile::tempdir().unwrap();
        let cwd = |d: &Path| std::fs::read_to_string(d.join("last-cwd")).unwrap();
        drop_files(d.path(), "out.png 10\n");
        agy_at(d.path()).generate_image(&ImageRequest::new("x")).await.unwrap();
        assert!(!Path::new(cwd(d.path()).trim()).exists(), "removed after success");
        std::fs::remove_file(d.path().join("drop-files.txt")).unwrap();
        assert!(agy_at(d.path()).generate_image(&ImageRequest::new("x")).await.is_err());
        assert!(!Path::new(cwd(d.path()).trim()).exists(), "removed after an error");
        // and after a timeout
        let mut slow = agy_at(d.path());
        slow.image_timeout = Duration::from_millis(500);
        let script = std::fs::read_to_string(d.path().join("agy")).unwrap().replace("env | cut", "sleep 2; env | cut");
        std::fs::write(d.path().join("agy"), script).unwrap();
        let e = slow.generate_image(&ImageRequest::new("x")).await.unwrap_err();
        assert!(matches!(e, LlmError::Network(..)), "{e}");
        assert!(!Path::new(cwd(d.path()).trim()).exists(), "removed after a timeout");
    }
}
