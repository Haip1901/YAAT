use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Không tìm thấy adb. Hãy đặt đường dẫn adb trong Cài đặt hoặc cài platform-tools.")]
    AdbNotFound,
    #[error("{}", crate::adb::explain(.0))]
    Adb(String),
    #[error("Hết thời gian chờ")]
    Timeout,
    #[error("Đã huỷ")]
    Cancelled,
    #[error("Lỗi I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("Lỗi JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub fn other(msg: impl Into<String>) -> Self {
        Error::Other(msg.into())
    }
}

/// Errors cross the Tauri boundary as plain strings.
impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
