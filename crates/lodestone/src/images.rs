//! Page images: resolving, loading and decoding the `<img>` elements of a document (HTML §4.8.3)
//! while the page is built, without a network.
//!
//! The `src` of each `<img>` is resolved against the document URL (`<base href>` is not
//! honoured yet, like for links). Then, for destination `Image`:
//! - `lode_net::policy::check_request` decides (scheme allowlist, bad ports, `file:` only from a
//!   `file:` document, mixed content);
//! - `data:` URLs go through `lode_net::data_url`;
//! - `file:` URLs are read with `lode_net::file::read_file` when [`crate::EngineConfig`] allows
//!   `file:` URLs, so a document the embedder gave a `file:` base URL cannot read files through
//!   its images when file access is off;
//! - `http:` and `https:` are allowed by policy but have no transport yet: they load nothing and
//!   the image is broken (the network milestone replaces this arm).
//!
//! Decoding is synchronous inside the page build and bounded per page by the limits table of
//! `docs/design/PHASE6_NETWORK_INPUT.md` section 4: at most `MAX_SUBRESOURCE_REQUESTS` distinct
//! URLs, `MAX_SUBRESOURCE_TOTAL_BYTES` of encoded data, `MAX_DECODED_IMAGES_TOTAL_BYTES` of
//! decoded pixels (a later image that would not fit fails; there is no eviction), and per image
//! the side, pixel and encoded-size limits of [`lode_image::ImageLimits`]. The results live in a
//! per-page resource map keyed by URL (fragment removed), so a URL used by several elements is
//! fetched and decoded once; a failure is remembered too. Every `<img>` with a `src` is loaded,
//! also one that styles hide (`display: none`).
//!
//! `background-image: url()` layers are loaded by [`load_backgrounds`] after the cascade, from
//! the `url()`s of the boxes of the layout tree, through the same resource map (so the same
//! limits, the same policy, one decode per URL even when an `<img>` uses it too). They are
//! resolved against the document URL: there is no per-sheet base URL yet, so a `url()` in an
//! external style sheet is relative to the document, not to the sheet.

use std::collections::HashMap;
use std::sync::Arc;

use lode_dom::Document;
use lode_image::{DecodedImage, ImageLimits};
use lode_net::Destination;
use lode_net::limits;
use lode_net::policy::{self, Initiator, Verdict};
use url::Url;

/// What the page build did about images (see [`crate::View::image_stats`]).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageStats {
    /// `<img>` elements with a `src` attribute.
    pub elements: usize,
    /// Distinct URLs looked up (the resource map's size).
    pub urls: usize,
    /// Decodes that succeeded.
    pub decoded: usize,
    /// URLs that gave no image: blocked by policy, not loadable (`http:`), unreadable or not a
    /// decodable image.
    pub failed: usize,
    /// Bytes of decoded pixels held.
    pub decoded_bytes: u64,
}

/// The images of one page.
#[derive(Debug, Default)]
pub(crate) struct PageImages {
    /// The decoded image of each `<img>` element that has one.
    pub by_node: lode_layout::ImageMap,
    pub stats: ImageStats,
    /// The images of `background-image: url()` layers, by the URL as written in the style (see
    /// [`lode_paint::BackgroundImages`]); a URL that gave no image is absent.
    pub backgrounds: lode_paint::BackgroundImages,
    /// Every URL looked up so far (also the failed ones, as `None`).
    resources: HashMap<Url, Option<Arc<DecodedImage>>>,
    /// Bytes of encoded data fetched so far.
    encoded_total: u64,
}

/// Loads the images of `document`, whose URL is `base`.
pub(crate) fn load(document: &Document, base: &Url, allow_file: bool) -> PageImages {
    let mut out = PageImages::default();
    for id in document.descendants(document.root()) {
        let Some(el) = document.element(id) else {
            continue;
        };
        if el.name != "img" {
            continue;
        }
        let Some(src) = el.attr("src") else {
            continue;
        };
        out.stats.elements += 1;
        let Some(url) = resolve(base, src) else {
            continue;
        };
        let image = out.fetch(base, url, allow_file);
        if let Some(image) = image {
            out.by_node.insert(id, image);
        }
    }
    out
}

impl PageImages {
    /// The image of `url`, loaded and decoded once (also a failure is remembered); `None` when it
    /// gave no image or the page already looked up [`limits::MAX_SUBRESOURCE_REQUESTS`] URLs.
    fn fetch(&mut self, base: &Url, url: Url, allow_file: bool) -> Option<Arc<DecodedImage>> {
        if let Some(known) = self.resources.get(&url) {
            return known.clone();
        }
        let loaded = if self.resources.len() >= limits::MAX_SUBRESOURCE_REQUESTS {
            None
        } else {
            load_one(
                base,
                &url,
                allow_file,
                &mut self.encoded_total,
                &mut self.stats,
            )
        };
        self.resources.insert(url, loaded.clone());
        self.stats.urls = self.resources.len();
        if loaded.is_none() {
            self.stats.failed += 1;
        }
        loaded
    }
}

/// Loads the images of the `background-image: url()` layers of `tree` (resolved against the
/// document URL `base`) into [`PageImages::backgrounds`]. Safe to call again after a restyle:
/// URLs already looked up are not fetched again.
pub(crate) fn load_backgrounds(
    images: &mut PageImages,
    tree: &lode_layout::LayoutTree,
    base: &Url,
    allow_file: bool,
) {
    for style_url in lode_layout::background_urls(tree, limits::MAX_SUBRESOURCE_REQUESTS) {
        if images.backgrounds.contains_key(&style_url) {
            continue;
        }
        let Some(url) = resolve(base, &style_url) else {
            continue;
        };
        if let Some(image) = images.fetch(base, url, allow_file) {
            images.backgrounds.insert(style_url, image);
        }
    }
}

/// Resolves an `src` value (leading and trailing ASCII white space removed) against the
/// document URL, fragment removed. `None` for an empty or invalid reference.
fn resolve(base: &Url, src: &str) -> Option<Url> {
    let src = src.trim_matches(|c: char| c.is_ascii_whitespace());
    if src.is_empty() {
        return None;
    }
    let mut url = base.join(src).ok()?;
    url.set_fragment(None);
    Some(url)
}

/// Fetches and decodes one URL; `None` when it gives no image.
fn load_one(
    document_url: &Url,
    url: &Url,
    allow_file: bool,
    encoded_total: &mut u64,
    stats: &mut ImageStats,
) -> Option<Arc<DecodedImage>> {
    match policy::check_request(url, Destination::Image, Initiator::Document(document_url)) {
        Verdict::Allow => {}
        // An upgraded URL would be loaded instead; only http(s) is upgraded and neither loads.
        _ => return None,
    }
    let bytes = match url.scheme() {
        "data" => {
            lode_net::data_url::decode_data_url(url, limits::MAX_IMAGE_BYTES)
                .ok()?
                .body
        }
        "file" if allow_file => lode_net::file::read_file(url, limits::MAX_IMAGE_BYTES).ok()?,
        // No transport yet: `http:` / `https:` images are broken images.
        _ => return None,
    };
    *encoded_total = encoded_total.saturating_add(bytes.len() as u64);
    if *encoded_total > limits::MAX_SUBRESOURCE_TOTAL_BYTES {
        return None;
    }
    // What is left of the decoded-pixel budget limits the pixels of this image.
    let left = limits::MAX_DECODED_IMAGES_TOTAL_BYTES.saturating_sub(stats.decoded_bytes);
    let image_limits = ImageLimits {
        max_encoded_bytes: limits::MAX_IMAGE_BYTES,
        max_side: limits::MAX_IMAGE_SIDE,
        max_pixels: limits::MAX_IMAGE_PIXELS.min(left / 4),
        ..ImageLimits::DEFAULT
    };
    let image = lode_image::decode(&bytes, &image_limits).ok()?;
    stats.decoded += 1;
    stats.decoded_bytes += image.byte_len();
    Some(Arc::new(image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn src_resolves_against_the_document() {
        let base = Url::parse("file:///a/b/page.html").unwrap();
        assert_eq!(
            resolve(&base, " img/x.png#frag ").unwrap().as_str(),
            "file:///a/b/img/x.png"
        );
        assert_eq!(
            resolve(&base, "/root.png").unwrap().as_str(),
            "file:///root.png"
        );
        assert!(resolve(&base, "   ").is_none());
        assert!(resolve(&base, "http://[bad").is_none());
    }
}
