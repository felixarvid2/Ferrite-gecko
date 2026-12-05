//! Named character references.
//!
//! This is a subset of the 2231 entries in the WHATWG table: the Latin-1 block
//! (all of which also have legacy no-semicolon forms), the markup-significant
//! entities, common punctuation, arrows, Greek letters and a few math/card
//! symbols. The full table is not yet included; unknown names are left as
//! literal text (`&name;`), which is what the spec does for unrecognised names.

/// Latin-1 entities for U+00A0..=U+00FF in code point order. All of them are
/// legacy entities (valid without the trailing semicolon).
const LATIN1: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
    "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
    "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

/// (name, replacement, legacy). `legacy` means the name is also recognised
/// without a trailing semicolon.
const OTHERS: &[(&str, &str, bool)] = &[
    ("amp", "&", true),
    ("AMP", "&", true),
    ("lt", "<", true),
    ("LT", "<", true),
    ("gt", ">", true),
    ("GT", ">", true),
    ("quot", "\"", true),
    ("QUOT", "\"", true),
    ("COPY", "\u{a9}", true),
    ("REG", "\u{ae}", true),
    ("apos", "'", false),
    ("hellip", "\u{2026}", false),
    ("mdash", "\u{2014}", false),
    ("ndash", "\u{2013}", false),
    ("lsquo", "\u{2018}", false),
    ("rsquo", "\u{2019}", false),
    ("sbquo", "\u{201a}", false),
    ("ldquo", "\u{201c}", false),
    ("rdquo", "\u{201d}", false),
    ("bdquo", "\u{201e}", false),
    ("lsaquo", "\u{2039}", false),
    ("rsaquo", "\u{203a}", false),
    ("euro", "\u{20ac}", false),
    ("trade", "\u{2122}", false),
    ("bull", "\u{2022}", false),
    ("dagger", "\u{2020}", false),
    ("Dagger", "\u{2021}", false),
    ("permil", "\u{2030}", false),
    ("prime", "\u{2032}", false),
    ("Prime", "\u{2033}", false),
    ("oline", "\u{203e}", false),
    ("frasl", "\u{2044}", false),
    ("ensp", "\u{2002}", false),
    ("emsp", "\u{2003}", false),
    ("thinsp", "\u{2009}", false),
    ("zwnj", "\u{200c}", false),
    ("zwj", "\u{200d}", false),
    ("lrm", "\u{200e}", false),
    ("rlm", "\u{200f}", false),
    ("circ", "\u{2c6}", false),
    ("tilde", "\u{2dc}", false),
    ("fnof", "\u{192}", false),
    ("OElig", "\u{152}", false),
    ("oelig", "\u{153}", false),
    ("Scaron", "\u{160}", false),
    ("scaron", "\u{161}", false),
    ("Yuml", "\u{178}", false),
    ("larr", "\u{2190}", false),
    ("uarr", "\u{2191}", false),
    ("rarr", "\u{2192}", false),
    ("darr", "\u{2193}", false),
    ("harr", "\u{2194}", false),
    ("lArr", "\u{21d0}", false),
    ("rArr", "\u{21d2}", false),
    ("hArr", "\u{21d4}", false),
    ("spades", "\u{2660}", false),
    ("clubs", "\u{2663}", false),
    ("hearts", "\u{2665}", false),
    ("diams", "\u{2666}", false),
    ("infin", "\u{221e}", false),
    ("ne", "\u{2260}", false),
    ("le", "\u{2264}", false),
    ("ge", "\u{2265}", false),
    ("asymp", "\u{2248}", false),
    ("equiv", "\u{2261}", false),
    ("sum", "\u{2211}", false),
    ("prod", "\u{220f}", false),
    ("minus", "\u{2212}", false),
    ("radic", "\u{221a}", false),
    ("part", "\u{2202}", false),
    ("forall", "\u{2200}", false),
    ("exist", "\u{2203}", false),
    ("empty", "\u{2205}", false),
    ("isin", "\u{2208}", false),
    ("cap", "\u{2229}", false),
    ("cup", "\u{222a}", false),
    ("int", "\u{222b}", false),
    ("there4", "\u{2234}", false),
    ("loz", "\u{25ca}", false),
    ("check", "\u{2713}", false),
    ("Alpha", "\u{391}", false),
    ("Beta", "\u{392}", false),
    ("Gamma", "\u{393}", false),
    ("Delta", "\u{394}", false),
    ("Theta", "\u{398}", false),
    ("Lambda", "\u{39b}", false),
    ("Pi", "\u{3a0}", false),
    ("Sigma", "\u{3a3}", false),
    ("Phi", "\u{3a6}", false),
    ("Omega", "\u{3a9}", false),
    ("alpha", "\u{3b1}", false),
    ("beta", "\u{3b2}", false),
    ("gamma", "\u{3b3}", false),
    ("delta", "\u{3b4}", false),
    ("epsilon", "\u{3b5}", false),
    ("theta", "\u{3b8}", false),
    ("lambda", "\u{3bb}", false),
    ("mu", "\u{3bc}", false),
    ("pi", "\u{3c0}", false),
    ("sigma", "\u{3c3}", false),
    ("phi", "\u{3c6}", false),
    ("omega", "\u{3c9}", false),
];

/// Longest name we ever look up (the longest entry in the full table is 32).
pub(crate) const MAX_NAME_LEN: usize = 32;

/// Looks up `name` (without `&` and `;`). With `needs_semicolon == false` only
/// the legacy names that may appear without a semicolon match.
pub(crate) fn lookup(
    name: &str,
    semicolon_present: bool,
) -> Option<std::borrow::Cow<'static, str>> {
    use std::borrow::Cow;
    if let Some(i) = LATIN1.iter().position(|&n| n == name) {
        let c = char::from_u32(0xA0 + i as u32)?;
        return Some(Cow::Owned(c.to_string()));
    }
    OTHERS
        .iter()
        .find(|(n, _, legacy)| *n == name && (semicolon_present || *legacy))
        .map(|(_, v, _)| Cow::Borrowed(*v))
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
    fn latin1_positions() {
        assert_eq!(lookup("nbsp", false).as_deref(), Some("\u{a0}"));
        assert_eq!(lookup("yuml", true).as_deref(), Some("\u{ff}"));
        assert_eq!(lookup("eacute", false).as_deref(), Some("\u{e9}"));
        assert_eq!(lookup("divide", true).as_deref(), Some("\u{f7}"));
    }

    #[test]
    fn legacy_rules() {
        assert!(lookup("amp", false).is_some());
        assert!(lookup("hellip", false).is_none());
        assert!(lookup("hellip", true).is_some());
    }
}
