//! Page images: resolving, loading and decoding the `<img>` elements of a document (HTML §4.8.3)
//! while the page is built, without a network.
//!
//! The `src` of each `<img>` is resolved against the document base URL (`<base href>`, see
//! [`crate::base_url`]); the document URL stays the initiator of the policy checks. Then, for destination `Image`:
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
//! also one that styles hide (`display: none`) or that says `loading="lazy"` (no lazy loading:
//! there is no scrolling-driven fetch to defer to, and loading is synchronous).
//!
//! After a DOM mutation ([`PageImages::sync`], called from the rendering update) the images of
//! inserted or changed `<img src>` are loaded the same way, with the same caps counted over the
//! whole life of the page: the resource map is never emptied, so removing an image or changing
//! its `src` does not free budget (no eviction).
//!
//! `background-image: url()` layers are loaded by [`load_backgrounds`] after the cascade, from
//! the `url()`s of the boxes of the layout tree, through the same resource map (so the same
//! limits, the same policy, one decode per URL even when an `<img>` uses it too). They are
//! absolute when they come from a style sheet (the sheet parser resolved them against the
//! sheet's URL, or the document base for `<style>`); only the relative ones of `style`
//! attributes are resolved here, against the document base URL.

use std::collections::HashMap;
use std::sync::Arc;

use lode_dom::{Document, NodeId};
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
#[derive(Debug)]
pub(crate) struct PageImages {
    /// The decoded image of each `<img>` element that has one.
    pub by_node: lode_layout::ImageMap,
    pub stats: ImageStats,
    /// The images of `background-image: url()` layers, by the URL as written in the style (see
    /// [`lode_paint::BackgroundImages`]); a URL that gave no image is absent.
    pub backgrounds: lode_paint::BackgroundImages,
    /// The document URL: the initiator of the policy checks.
    document_url: Url,
    /// The document base URL `src` values resolve against.
    base: Url,
    allow_file: bool,
    /// Every URL looked up so far and its result; kept for the life of the page, so an already
    /// decoded URL is reused and the page-wide caps keep counting across mutations.
    resources: HashMap<Url, Option<Arc<DecodedImage>>>,
    encoded_total: u64,
    /// The URL each `<img>` node was last synced to (also for one that failed to load), to see
    /// which nodes changed. Node ids are never reused inside a document today; the sync
    /// compares against the live document anyway, so a stale entry cannot attach to a new node.
    node_urls: HashMap<NodeId, Url>,
}

/// Loads the images of `document`, whose URL is `document_url` and whose base URL is `base`.
pub(crate) fn load(
    document: &Document,
    document_url: &Url,
    base: &Url,
    allow_file: bool,
) -> PageImages {
    let mut out = PageImages {
        by_node: lode_layout::ImageMap::new(),
        stats: ImageStats::default(),
        document_url: document_url.clone(),
        base: base.clone(),
        allow_file,
        resources: HashMap::new(),
        encoded_total: 0,
        node_urls: HashMap::new(),
        backgrounds: lode_paint::BackgroundImages::default(),
    };
    out.sync(document);
    out
}

impl PageImages {
    /// Changes the base URL `src` values resolve against (a `<base>` changed). The caller
    /// follows with [`PageImages::sync`]. Background images are keyed by the URL as written, so
    /// they are forgotten and looked up again after the next layout.
    pub(crate) fn set_base(&mut self, base: &Url) {
        if self.base != *base {
            self.base = base.clone();
            self.backgrounds.clear();
        }
    }

    /// Brings the images in line with the document after it changed: every connected `<img>`
    /// with a `src` has the image of its current URL (loaded under the same policy and the same
    /// page-wide caps as at page build, a known URL reused), and nodes that are gone, are no
    /// longer an `<img>` or lost their `src` have no entry.
    /// The walk is linear in the document; a flush restyles the whole document anyway.
    pub(crate) fn sync(&mut self, document: &Document) {
        let mut live: HashMap<NodeId, Url> = HashMap::new();
        let mut elements = 0;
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
            elements += 1;
            let Some(url) = resolve(&self.base, src) else {
                continue;
            };
            if self.node_urls.get(&id) != Some(&url) {
                match self.image_of(&url) {
                    Some(image) => {
                        self.by_node.insert(id, image);
                    }
                    None => {
                        self.by_node.remove(&id);
                    }
                }
            }
            live.insert(id, url);
        }
        self.stats.elements = elements;
        self.by_node.retain(|id, _| live.contains_key(id));
        self.node_urls = live;
        self.stats.urls = self.resources.len();
    }

    /// The image of `url`: from the resource map, or loaded now if the request cap allows.
    fn image_of(&mut self, url: &Url) -> Option<Arc<DecodedImage>> {
        if let Some(known) = self.resources.get(url) {
            return known.clone();
        }
        let loaded = if self.resources.len() >= limits::MAX_SUBRESOURCE_REQUESTS {
            None
        } else {
            load_one(
                &self.document_url,
                url,
                self.allow_file,
                &mut self.encoded_total,
                &mut self.stats,
            )
        };
        self.resources.insert(url.clone(), loaded.clone());
        self.stats.urls = self.resources.len();
        if loaded.is_none() {
            self.stats.failed += 1;
        }
        loaded
    }
}

/// Loads the images of the `background-image: url()` layers of `tree` (absolute, or resolved
/// against the document base URL) into [`PageImages::backgrounds`]. Safe to call again after a restyle:
/// URLs already looked up are not fetched again.
pub(crate) fn load_backgrounds(images: &mut PageImages, tree: &lode_layout::LayoutTree) {
    for style_url in lode_layout::background_urls(tree, limits::MAX_SUBRESOURCE_REQUESTS) {
        if images.backgrounds.contains_key(&style_url) {
            continue;
        }
        let Some(url) = resolve(&images.base, &style_url) else {
            continue;
        };
        if let Some(image) = images.image_of(&url) {
            images.backgrounds.insert(style_url, image);
        }
    }
}

/// Whether the mutations in `batch` can change the page's images: an overflowed log, a child
/// list change, or an attribute change of `src` (the element is checked by the sync).
pub(crate) fn affects(batch: &lode_dom::MutationBatch) -> bool {
    batch.overflowed
        || batch.records.iter().any(|m| match m {
            lode_dom::Mutation::Attribute { name, .. } => name == "src",
            lode_dom::Mutation::Text { .. } => false,
            // `Children` and any kind added later.
            _ => true,
        })
}

/// Resolves an `src` value (leading and trailing ASCII white space removed) against the
/// document base URL, fragment removed. `None` for an empty or invalid reference.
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

    /// A 1x1 PNG whose pixel is `(r, g, b)`, as a `data:` URL.
    fn tiny(r: u8, g: u8, b: u8) -> String {
        fn crc(bytes: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for &x in bytes {
                c ^= u32::from(x);
                for _ in 0..8 {
                    c = if c & 1 != 0 {
                        0xEDB8_8320 ^ (c >> 1)
                    } else {
                        c >> 1
                    };
                }
            }
            !c
        }
        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let mut body = kind.to_vec();
            body.extend_from_slice(data);
            out.extend_from_slice(&body);
            out.extend_from_slice(&crc(&body).to_be_bytes());
        }
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        chunk(&mut png, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
        // zlib: stored block of the 4 bytes (filter 0, r, g, b).
        let raw = [0u8, r, g, b];
        let mut adler = (1u32, 0u32);
        for &x in &raw {
            adler.0 = (adler.0 + u32::from(x)) % 65521;
            adler.1 = (adler.1 + adler.0) % 65521;
        }
        let mut z = vec![0x78, 0x01, 0x01, 4, 0, !4, 0xFF];
        z.extend_from_slice(&raw);
        z.extend_from_slice(&((adler.1 << 16) | adler.0).to_be_bytes());
        chunk(&mut png, b"IDAT", &z);
        chunk(&mut png, b"IEND", &[]);
        let mut url = String::from("data:image/png;base64,");
        let t = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for c in png.chunks(3) {
            let n = (u32::from(c[0]) << 16)
                | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
                | u32::from(*c.get(2).unwrap_or(&0));
            for k in 0..4 {
                url.push(if k <= c.len() {
                    t[(n >> (18 - 6 * k) & 63) as usize] as char
                } else {
                    '='
                });
            }
        }
        url
    }

    fn img_ids(doc: &Document) -> Vec<NodeId> {
        doc.descendants(doc.root())
            .filter(|&n| doc.is_element(n, "img"))
            .collect()
    }

    #[test]
    fn sync_follows_inserted_changed_and_removed_images() {
        let base = Url::parse("https://example.test/").unwrap();
        let a = tiny(255, 0, 0);
        let b = tiny(0, 0, 255);
        let mut doc = lode_html::parse(&format!("<body><img id=x src=\"{a}\">"));
        let mut imgs = load(&doc, &base, &base, false);
        let x = img_ids(&doc)[0];
        assert_eq!(imgs.by_node.len(), 1);
        let first = imgs.by_node[&x].clone();

        // Changed src: the node gets the new image.
        doc.set_attribute(x, "src", b.clone());
        imgs.sync(&doc);
        assert_eq!(imgs.by_node.len(), 1);
        assert!(!Arc::ptr_eq(&imgs.by_node[&x], &first));
        assert_eq!((imgs.stats.urls, imgs.stats.decoded), (2, 2));

        // Back to a known URL: reused, not decoded again.
        doc.set_attribute(x, "src", a.clone());
        imgs.sync(&doc);
        assert!(Arc::ptr_eq(&imgs.by_node[&x], &first));
        assert_eq!((imgs.stats.urls, imgs.stats.decoded), (2, 2));

        // Inserted: a second image.
        let n = doc.create_element("img", Vec::new());
        doc.set_attribute(n, "src", b.clone());
        let body = doc
            .children(doc.root())
            .next()
            .and_then(|h| doc.children(h).nth(1));
        doc.append_child(body.unwrap_or(doc.root()), n).unwrap();
        imgs.sync(&doc);
        assert_eq!(imgs.by_node.len(), 2);
        assert_eq!(imgs.stats.elements, 2);

        // `src` removed: the entry goes. A broken `src` too.
        doc.remove_attribute(x, "src");
        imgs.sync(&doc);
        assert!(!imgs.by_node.contains_key(&x));
        assert_eq!(imgs.stats.elements, 1);
        doc.set_attribute(n, "src", "data:image/png;base64,AAAA");
        imgs.sync(&doc);
        assert!(imgs.by_node.is_empty());

        // Removed node: its entry is gone even though the node still exists detached.
        doc.set_attribute(n, "src", a);
        imgs.sync(&doc);
        assert!(imgs.by_node.contains_key(&n));
        doc.detach(n);
        imgs.sync(&doc);
        assert!(imgs.by_node.is_empty());
        assert_eq!(imgs.stats.elements, 0);
    }

    #[test]
    fn the_request_cap_holds_across_syncs() {
        let base = Url::parse("https://example.test/").unwrap();
        let mut doc = lode_html::parse("<body>");
        let mut imgs = load(&doc, &base, &base, false);
        let body = doc
            .descendants(doc.root())
            .find(|&n| doc.is_element(n, "body"))
            .unwrap();
        let total = limits::MAX_SUBRESOURCE_REQUESTS + 5;
        for i in 0..total {
            let n = doc.create_element("img", Vec::new());
            doc.set_attribute(n, "src", tiny((i % 256) as u8, (i / 256) as u8, 7));
            doc.append_child(body, n).unwrap();
            if i % 300 == 0 {
                imgs.sync(&doc);
            }
        }
        imgs.sync(&doc);
        // Looked-up URLs include the 5 refused ones (remembered as failures).
        assert_eq!(imgs.stats.urls, total);
        assert_eq!(imgs.stats.decoded, limits::MAX_SUBRESOURCE_REQUESTS);
        assert_eq!(imgs.stats.failed, 5);
        assert_eq!(imgs.by_node.len(), limits::MAX_SUBRESOURCE_REQUESTS);
        assert_eq!(imgs.stats.elements, total);
    }
}
