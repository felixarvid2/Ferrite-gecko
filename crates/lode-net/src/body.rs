//! Bounded body reading.

use std::io::{ErrorKind, Read};
use std::time::Instant;

use crate::limits::BODY_CHUNK_BYTES;
use crate::request::{CancelToken, FetchError};

/// Reads `reader` to the end, at most `limit` bytes.
///
/// The reader is wrapped in `take(limit + 1)` (saturating): reading one byte more than the limit
/// proves the body is too large without ever buffering more than `limit + 1` bytes. Data is
/// read in [`BODY_CHUNK_BYTES`] chunks; before each read the cancel token and the deadline are
/// checked, so the call returns [`FetchError::Cancelled`] or [`FetchError::TimedOut`] after at
/// most one more read. A single blocking `read` cannot be interrupted from here: a transport
/// whose reads can block forever must apply its own read timeout (`limits::READ_TIMEOUT`).
///
/// `Interrupted` errors are retried (each retry re-checks cancel and deadline); other read errors
/// become [`FetchError::Io`].
pub fn read_body(
    reader: &mut dyn Read,
    limit: u64,
    deadline: Instant,
    cancel: &CancelToken,
) -> Result<Vec<u8>, FetchError> {
    let max = limit.saturating_add(1);
    let mut reader = reader.take(max);
    let mut out: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; BODY_CHUNK_BYTES];
    loop {
        if cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(FetchError::TimedOut);
        }
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(FetchError::Io(e.to_string())),
        };
        out.extend_from_slice(&chunk[..n]);
        if out.len() as u64 > limit {
            return Err(FetchError::TooLarge { limit });
        }
    }
    Ok(out)
}
