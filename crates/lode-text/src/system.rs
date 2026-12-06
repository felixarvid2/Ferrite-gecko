//! Opt-in system fonts: discovery and matching through `fontique`, loaded lazily.
//!
//! Font files come from the local machine (fontconfig, DirectWrite, Core Text, or directories
//! the embedder names), never from the page. They are still treated as untrusted input to the
//! parser: at most [`MAX_SYSTEM_FACES`] faces are loaded per [`FontContext`](crate::FontContext),
//! a file larger than [`MAX_FONT_FILE_BYTES`] is skipped before it is read, and a font skrifa
//! cannot parse is skipped. Loaded faces get ids from `FIRST_DYNAMIC_FONT_ID` on, in load order.

use crate::{FIRST_DYNAMIC_FONT_ID, Face, FontId, FontQuery};
use fontique::{
    Attributes, Blob, Collection, CollectionOptions, FallbackKey, FontInfo, FontStyle, FontWeight,
    FontWidth, QueryStatus, Script, SourceCache, SourceKind,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

/// The most system faces one [`FontContext`](crate::FontContext) loads (named matches and script
/// fallbacks together). Past it, lookups that would need another face find nothing.
pub const MAX_SYSTEM_FACES: usize = 64;

/// The largest font file (bytes) that is loaded. Larger files are skipped without being read.
pub const MAX_FONT_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// Bound on the lookup caches (distinct names, distinct fallback characters).
const MAX_CACHE_ENTRIES: usize = 1024;

struct Loaded {
    face: Arc<Face>,
    /// Loaded for a named family (as opposed to script fallback).
    named: bool,
}

struct Inner {
    collection: Collection,
    cache: SourceCache,
    /// `(source id, index in file)` to the loaded slot (`None`: skipped).
    by_source: HashMap<(u64, u32), Option<u16>>,
    names: HashMap<(String, u16, bool), Option<u16>>,
    fallback: HashMap<char, Option<u16>>,
}

pub(crate) struct SystemFonts {
    inner: Mutex<Inner>,
    loaded: RwLock<Vec<Loaded>>,
    max_faces: usize,
    max_file_bytes: u64,
}

impl std::fmt::Debug for SystemFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemFonts")
            .field("loaded", &self.len())
            .finish()
    }
}

impl SystemFonts {
    /// The operating system's fonts.
    pub(crate) fn system(max_faces: usize, max_file_bytes: u64) -> SystemFonts {
        let collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: true,
        });
        SystemFonts::new(collection, max_faces, max_file_bytes)
    }

    /// Only the fonts in the given directories (or files).
    pub(crate) fn from_paths(
        paths: &[PathBuf],
        max_faces: usize,
        max_file_bytes: u64,
    ) -> SystemFonts {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        collection.load_fonts_from_paths(paths);
        SystemFonts::new(collection, max_faces, max_file_bytes)
    }

    fn new(collection: Collection, max_faces: usize, max_file_bytes: u64) -> SystemFonts {
        SystemFonts {
            inner: Mutex::new(Inner {
                collection,
                cache: SourceCache::default(),
                by_source: HashMap::new(),
                names: HashMap::new(),
                fallback: HashMap::new(),
            }),
            loaded: RwLock::new(Vec::new()),
            max_faces: max_faces.min(usize::from(u16::MAX - FIRST_DYNAMIC_FONT_ID)),
            max_file_bytes,
        }
    }

    pub(crate) fn face(&self, id: u16) -> Option<Arc<Face>> {
        let slot = usize::from(id.checked_sub(FIRST_DYNAMIC_FONT_ID)?);
        self.loaded.read().ok()?.get(slot).map(|l| l.face.clone())
    }

    /// Ids of the faces loaded for named families, in load order.
    pub(crate) fn named_ids(&self) -> Vec<u16> {
        self.ids(true)
    }

    /// Ids of the faces loaded as script fallbacks, in load order.
    pub(crate) fn fallback_ids(&self) -> Vec<u16> {
        self.ids(false)
    }

    fn ids(&self, named: bool) -> Vec<u16> {
        let Ok(loaded) = self.loaded.read() else {
            return Vec::new();
        };
        loaded
            .iter()
            .enumerate()
            .filter(|(_, l)| l.named == named)
            .filter_map(|(i, _)| u16::try_from(i).ok())
            .map(|i| FIRST_DYNAMIC_FONT_ID + i)
            .collect()
    }

    /// How many system faces are loaded.
    pub(crate) fn len(&self) -> usize {
        self.loaded.read().map_or(0, |l| l.len())
    }

    /// The best system face of the first family in `names` the collection has, for the query's
    /// weight and style. `None` when no listed family exists or its face cannot be loaded.
    pub(crate) fn select_named<S: AsRef<str>>(
        &self,
        query: &FontQuery,
        names: &[S],
    ) -> Option<FontId> {
        let mut inner = self.inner.lock().ok()?;
        for name in names {
            let name = name.as_ref();
            let key = (name.to_ascii_lowercase(), query.weight, query.italic);
            let slot = match inner.names.get(&key) {
                Some(&hit) => hit,
                None => {
                    let found = self.match_name(&mut inner, name, query);
                    if inner.names.len() < MAX_CACHE_ENTRIES {
                        inner.names.insert(key, found);
                    }
                    found
                }
            };
            if let Some(slot) = slot {
                return Some(FontId(FIRST_DYNAMIC_FONT_ID + slot));
            }
        }
        None
    }

    fn match_name(&self, inner: &mut Inner, name: &str, query: &FontQuery) -> Option<u16> {
        let family = inner.collection.family_by_name(name)?;
        let style = if query.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        let info = family.match_font(
            FontWidth::NORMAL,
            style,
            FontWeight::new(f32::from(query.weight)),
            false,
        )?;
        self.load_info(inner, info)
    }

    fn load_info(&self, inner: &mut Inner, info: &FontInfo) -> Option<u16> {
        let key = (info.source().id().to_u64(), info.index());
        if let Some(&hit) = inner.by_source.get(&key) {
            return hit;
        }
        let slot = self.load_info_uncached(inner, info);
        if inner.by_source.len() < MAX_CACHE_ENTRIES.max(self.max_faces * 4) {
            inner.by_source.insert(key, slot);
        }
        slot
    }

    fn load_info_uncached(&self, inner: &mut Inner, info: &FontInfo) -> Option<u16> {
        if self.len() >= self.max_faces {
            return None;
        }
        // Check the size before the file is read or mapped.
        let too_big = match info.source().kind() {
            SourceKind::Path(path) => std::fs::metadata(path)
                .map(|m| m.len() > self.max_file_bytes)
                .unwrap_or(true),
            SourceKind::Memory(blob) => blob.len() as u64 > self.max_file_bytes,
        };
        if too_big {
            return None;
        }
        let blob = info.load(Some(&mut inner.cache))?;
        self.add(blob, info.index(), true)
    }

    /// Parses and stores a face; `None` (skipped) when it does not parse or a cap is reached.
    fn add(&self, blob: Blob<u8>, index: u32, named: bool) -> Option<u16> {
        if blob.len() as u64 > self.max_file_bytes {
            return None;
        }
        let (data, _) = blob.into_raw_parts();
        let face = Face::from_source(data, index)?;
        let mut loaded = self.loaded.write().ok()?;
        if loaded.len() >= self.max_faces {
            return None;
        }
        loaded.push(Loaded {
            face: Arc::new(face),
            named,
        });
        u16::try_from(loaded.len() - 1).ok()
    }

    /// A system face with a glyph for `c`, found through the platform's script-based fallback
    /// (the first face that covers `c`); `None` when there is none.
    pub(crate) fn fallback_for(&self, c: char, query: &FontQuery) -> Option<FontId> {
        let mut inner = self.inner.lock().ok()?;
        let slot = match inner.fallback.get(&c) {
            Some(&hit) => hit,
            None => {
                let found = self.find_fallback(&mut inner, c, query);
                if inner.fallback.len() < MAX_CACHE_ENTRIES {
                    inner.fallback.insert(c, found);
                }
                found
            }
        };
        slot.map(|s| FontId(FIRST_DYNAMIC_FONT_ID + s))
    }

    fn find_fallback(&self, inner: &mut Inner, c: char, query: &FontQuery) -> Option<u16> {
        if self.len() >= self.max_faces {
            return None;
        }
        let mut best: Option<(Blob<u8>, u32)> = None;
        {
            let Inner {
                collection, cache, ..
            } = &mut *inner;
            let mut q = collection.query(cache);
            q.set_families(std::iter::empty::<&str>());
            q.set_attributes(Attributes {
                width: FontWidth::NORMAL,
                style: if query.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                weight: FontWeight::new(f32::from(query.weight)),
            });
            q.set_fallbacks(FallbackKey::new(script_of(c), None));
            q.matches_with(|font| {
                let has = font.in_unicode_range(c)
                    && font
                        .charmap()
                        .is_some_and(|m| m.map(u32::from(c)).is_some_and(|g| g != 0));
                if has {
                    best = Some((font.blob.clone(), font.index));
                    QueryStatus::Stop
                } else {
                    QueryStatus::Continue
                }
            });
        }
        let (blob, index) = best?;
        // The same file can serve many characters: reuse its slot.
        let key = (blob.id() | (1 << 63), index);
        if let Some(&hit) = inner.by_source.get(&key) {
            return hit;
        }
        let slot = self.add(blob, index, false);
        if inner.by_source.len() < MAX_CACHE_ENTRIES.max(self.max_faces * 4) {
            inner.by_source.insert(key, slot);
        }
        slot
    }
}

/// A rough ISO 15924 script for the fallback lookup (the common scripts; anything else maps
/// to Latin). The platform's fallback list for that script is then searched for a face that
/// has the character.
fn script_of(c: char) -> Script {
    let tag: &[u8; 4] = match c as u32 {
        0x0370..=0x03FF | 0x1F00..=0x1FFF => b"Grek",
        0x0400..=0x052F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => b"Cyrl",
        0x0530..=0x058F => b"Armn",
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => b"Hebr",
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            b"Arab"
        }
        0x0900..=0x097F => b"Deva",
        0x0980..=0x09FF => b"Beng",
        0x0B80..=0x0BFF => b"Taml",
        0x0E00..=0x0E7F => b"Thai",
        0x10A0..=0x10FF => b"Geor",
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => b"Hang",
        0x3040..=0x309F => b"Hira",
        0x30A0..=0x30FF => b"Kana",
        0x2E80..=0x2FDF
        | 0x3000..=0x303F
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF
        | 0x20000..=0x2FFFF => b"Hani",
        0x1F300..=0x1FAFF | 0x2600..=0x27BF => b"Zsye",
        _ => b"Latn",
    };
    Script::from_bytes(*tag)
}
