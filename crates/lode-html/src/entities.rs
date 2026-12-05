//! Named character references: the full WHATWG table (2231 entries), generated
//! into [`crate::entities_table`] by `tools/gen_entities.py`.

use crate::entities_table::ENTITIES;
pub(crate) use crate::entities_table::MAX_NAME_LEN;

/// Looks up an exact table key: a name with its trailing `;`, or a legacy name
/// without one (`"amp"`, `"amp;"`). Binary search over the sorted table.
pub(crate) fn lookup(key: &str) -> Option<&'static str> {
    ENTITIES
        .binary_search_by(|(k, _)| k.as_bytes().cmp(key.as_bytes()))
        .ok()
        .map(|i| ENTITIES[i].1)
}

/// The replacement for numeric references in 0x80..=0x9F (the Windows-1252 table).
pub(crate) fn c1_replacement(code: u32) -> Option<char> {
    const T: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039,
        0x152, 0x8D, 0x17D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
        0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0x9D, 0x17E, 0x178,
    ];
    if (0x80..=0x9F).contains(&code) {
        char::from_u32(T[(code - 0x80) as usize])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_complete_and_sorted() {
        assert_eq!(ENTITIES.len(), 2231);
        assert!(ENTITIES.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(ENTITIES.iter().all(|(k, _)| k.len() <= MAX_NAME_LEN));
    }

    #[test]
    fn exact_lookup() {
        assert_eq!(lookup("nbsp"), Some("\u{a0}"));
        assert_eq!(lookup("amp;"), Some("&"));
        assert_eq!(lookup("hellip"), None);
        assert_eq!(lookup("hellip;"), Some("\u{2026}"));
        assert_eq!(lookup("NotEqualTilde;"), Some("\u{2242}\u{338}"));
        assert_eq!(lookup("CounterClockwiseContourIntegral;"), Some("\u{2233}"));
    }
}
