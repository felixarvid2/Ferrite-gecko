//! The `file:` loader. Moved from `lodestone`'s `read_file`; behaviour unchanged.
//!
//! Whether a `file:` load is *allowed* is decided elsewhere ([`crate::policy`], the engine
//! configuration and the delegate). This function only reads.

use std::fmt;
use std::io::Read;

use url::Url;

/// Why a `file:` read failed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileError {
    /// The URL has no local path (for example a non-empty host on Unix).
    InvalidUrl,
    /// The target is not a regular file (directory, device, FIFO); it is not opened.
    NotRegularFile,
    /// The file is larger than the limit.
    TooLarge { limit: u64 },
    /// Any other I/O failure (message of the OS error).
    Io(String),
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileError::InvalidUrl => f.write_str("invalid file: URL"),
            FileError::NotRegularFile => f.write_str("not a regular file"),
            FileError::TooLarge { limit } => write!(f, "file larger than {limit} bytes"),
            FileError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for FileError {}

/// Reads the regular file a `file:` URL names, at most `limit` bytes (`limit + 1` is read,
/// saturating, to detect an oversized file). Non-regular files fail before being opened.
pub fn read_file(url: &Url, limit: u64) -> Result<Vec<u8>, FileError> {
    let path = url.to_file_path().map_err(|()| FileError::InvalidUrl)?;
    let meta = std::fs::metadata(&path).map_err(|e| FileError::Io(e.to_string()))?;
    if !meta.is_file() {
        return Err(FileError::NotRegularFile);
    }
    let file = std::fs::File::open(&path).map_err(|e| FileError::Io(e.to_string()))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| FileError::Io(e.to_string()))?;
    if bytes.len() as u64 > limit {
        return Err(FileError::TooLarge { limit });
    }
    Ok(bytes)
}
