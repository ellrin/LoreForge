//! Provider errors, worded for the user (Traditional Chinese).

/// The engine's name on screen: a provider id (`claude-subscription:claude-sonnet-5-5`) says nothing to him.
fn who(id: &str) -> String {
    if let Some(m) = id.strip_prefix("agy:") {
        return format!("Antigravity {m}").trim_end().to_string();
    }
    crate::Catalog::bundled().engine_name(id).unwrap_or_else(|| id.to_string())
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("尚未設定：{0}")]
    NotConfigured(String),
    /// Could not reach the engine (offline, server down, timeout).
    #[error("無法連線到 {who}：{1}", who = who(.0))]
    Network(String, String),
    /// Status 0: a command line, which has none (「回傳 0」 told him nothing).
    #[error("{who} {code}：{2}", who = who(.0), code = if *.1 == 0 { "沒有完成".to_string() } else { format!("回傳 {}", .1) })]
    Api(String, u16, String),
    /// `stop_reason: refusal` (after any server-side fallback).
    #[error("{who} 拒絕了這個請求（{1}）", who = who(.0))]
    Refused(String, String),
    /// `stop_reason: max_tokens` / `finish_reason: length`.
    #[error("{who} 的回覆太長，被截斷了", who = who(.0))]
    Truncated(String),
    #[error("{who} 的回覆不能用：{1}", who = who(.0))]
    Parse(String, String),
    /// The request asks for something this engine cannot do (images, web search).
    #[error("{who} 不支援{1}", who = who(.0))]
    Unsupported(String, String),
}

/// The name JELearner used; kept so its code migrates with a `use` change.
pub type ProviderError = LlmError;

impl LlmError {
    /// Worth trying again later or on another engine (network trouble, 429, 5xx).
    pub fn is_transient(&self) -> bool {
        match self {
            LlmError::Network(..) => true,
            LlmError::Api(_, s, _) => *s == 429 || *s == 529 || *s >= 500,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_names_the_engine_as_the_menu_does() {
        let e = LlmError::Parse("claude-subscription:claude-sonnet-5-5".into(), "x".into());
        assert_eq!(e.to_string(), "Claude Sonnet 的回覆不能用：x");
        assert_eq!(LlmError::Api("Claude 訂閱".into(), 0, "額度用完".into()).to_string(), "Claude 訂閱 沒有完成：額度用完");
        assert!(LlmError::Truncated("mock".into()).to_string().starts_with("mock "));
    }
}
