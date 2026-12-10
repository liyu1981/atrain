//! Typed errors with stable CLI exit codes.
//!
//! Exit codes (doc/plan.md section 10):
//! 0 success, 1 runtime/IO/parse, 2 usage/config, 3 integrity,
//! 4 git/LFS precondition, 5 seal aborted (hard cap).

/// Process exit code for an atrain failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("json: {0}")]
    Json(#[from] serde_json::Error),

    #[error("time: {0}")]
    Time(#[from] time::Error),

    #[error("config: {0}")]
    Config(String),

    #[error("not initialized: {0} (run `atrain init` first)")]
    NotInitialized(String),

    #[error("invalid record: {0}")]
    InvalidRecord(String),

    #[error("integrity: {0}")]
    Integrity(String),

    #[error("git/LFS precondition: {0}")]
    Git(String),

    #[error("seal aborted: {0}")]
    SealAborted(String),
}

impl Error {
    /// CLI exit code for this error class.
    pub fn exit_code(&self) -> i32 {
        match self {
            Error::Io(_) | Error::Json(_) | Error::Time(_) => 1,
            Error::Config(_) | Error::NotInitialized(_) => 2,
            Error::InvalidRecord(_) | Error::Integrity(_) => 3,
            Error::Git(_) => 4,
            Error::SealAborted(_) => 5,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
