//! `strict-origin-when-cross-origin` (the default Referrer Policy), computed by the engine.

use url::Url;

use crate::limits::MAX_REFERRER_BYTES;
use crate::policy::is_potentially_trustworthy;

/// The `Referer` for a request from the document at `source` to `target`, or `None`.
///
/// - Only `http` and `https` documents send a referrer, and only to `http(s)` targets
///   (`about:`, `data:`, `blob:`, `file:` sources send none).
/// - Credentials and the fragment are removed.
/// - Downgrade (`https` source, target not potentially trustworthy): none.
/// - Same origin: the full URL (path and query), or just the origin if longer than
///   [`MAX_REFERRER_BYTES`].
/// - Cross origin: the origin only (`https://example.com/`).
pub fn referrer_for(source: &Url, target: &Url) -> Option<Url> {
    if !matches!(source.scheme(), "http" | "https") || !matches!(target.scheme(), "http" | "https")
    {
        return None;
    }
    if source.scheme() == "https" && !is_potentially_trustworthy(target) {
        return None;
    }
    let mut stripped = source.clone();
    let _ = stripped.set_username("");
    let _ = stripped.set_password(None);
    stripped.set_fragment(None);

    let same_origin = source.origin() == target.origin();
    if same_origin && stripped.as_str().len() <= MAX_REFERRER_BYTES {
        return Some(stripped);
    }
    stripped.set_path("/");
    stripped.set_query(None);
    Some(stripped)
}
