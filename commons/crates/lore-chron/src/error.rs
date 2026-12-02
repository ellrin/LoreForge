//! FROZEN.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("格式錯誤（{file}）：{message}")]
    Format { file: String, message: String },
    #[error("找不到：{0}")]
    NotFound(String),
    #[error("不接受：{0}")]
    Invalid(String),
    #[error("索引：{0}")]
    Index(String),
}

pub type Result<T> = std::result::Result<T, Error>;
