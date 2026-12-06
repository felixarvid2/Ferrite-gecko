use super::*;
use crate::encoding::{Encoding, decode};

const F: &str = "\u{FFFD}";

#[test]
fn shift_jis() {
    assert_eq!(decode_shift_jis(b"\x82\xA0"), "\u{3042}");
    assert_eq!(decode_shift_jis(b"\x93\xFA\x96\x7B\x8C\xEA"), "日本語");
    assert_eq!(decode_shift_jis(b"\x81\x40"), "\u{3000}");
    assert_eq!(
        decode_shift_jis(b"a\x5C\x7E\x80\xB1\xDF"),
        "a\\~\u{80}\u{FF71}\u{FF9F}"
    );
    // Pointers 8836..=10715 are the private use area U+E000...
    assert_eq!(decode_shift_jis(b"\xF0\x40"), "\u{E000}");
    // Lone bytes the encoding does not use.
    assert_eq!(
        decode_shift_jis(b"\xA0\xFD\xFE\xFF"),
        format!("{F}{F}{F}{F}")
    );
    // Truncated lead at the end.
    assert_eq!(decode_shift_jis(b"a\x82"), format!("a{F}"));
    // An ASCII byte that is not a trail byte is decoded again; a high one is consumed.
    assert_eq!(decode_shift_jis(b"\x82 b"), format!("{F} b"));
    assert_eq!(decode_shift_jis(b"\x82\xFDb"), format!("{F}b"));
    assert_eq!(decode_shift_jis(b"\x82\x7F"), format!("{F}\u{7F}"));
}

#[test]
fn euc_jp() {
    assert_eq!(decode_euc_jp(b"\xA4\xA2"), "\u{3042}");
    assert_eq!(decode_euc_jp(b"\xC6\xFC\xCB\xDC\xB8\xEC"), "日本語");
    assert_eq!(decode_euc_jp(b"\xA1\xA1"), "\u{3000}");
    // Half-width katakana.
    assert_eq!(decode_euc_jp(b"\x8E\xB1\x8E\xDF"), "\u{FF71}\u{FF9F}");
    // JIS X 0212 through 0x8F.
    assert_eq!(decode_euc_jp(b"\x8F\xB0\xA1"), "\u{4E02}");
    // The 0x8F flag is reset after the character.
    assert_eq!(decode_euc_jp(b"\x8F\xB0\xA1\xA4\xA2"), "\u{4E02}\u{3042}");
    // Errors.
    assert_eq!(decode_euc_jp(b"\xA4"), F);
    assert_eq!(decode_euc_jp(b"\xA4 x"), format!("{F} x"));
    assert_eq!(decode_euc_jp(b"\x8E x"), format!("{F} x"));
    assert_eq!(decode_euc_jp(b"\x8E\xE0"), F); // outside 0xA1..=0xDF; consumed
    assert_eq!(decode_euc_jp(b"\x8F x"), format!("{F} x"));
    assert_eq!(decode_euc_jp(b"\x8F"), F);
    assert_eq!(decode_euc_jp(b"\xA2\xAF"), F); // unmapped pointer 108, consumed
    assert_eq!(decode_euc_jp(b"\x80\x90\xA0\xFF"), format!("{F}{F}{F}{F}"));
    // The 0x8F flag does not leak into the next character after an error.
    assert_eq!(decode_euc_jp(b"\x8F\xB0 \xA4\xA2"), format!("{F} \u{3042}"));
}

#[test]
fn euc_kr() {
    assert_eq!(decode_euc_kr(b"\xB0\xA1"), "\u{AC00}");
    assert_eq!(decode_euc_kr(b"\xC7\xD1"), "\u{D55C}");
    assert_eq!(decode_euc_kr(b"a\xB0\xA1b"), "a\u{AC00}b");
    assert_eq!(decode_euc_kr(b"\xB0"), F);
    assert_eq!(decode_euc_kr(b"\xB0 b"), format!("{F} b"));
    // 0x40 is below the first trail byte 0x41 and ASCII: decoded again.
    assert_eq!(decode_euc_kr(b"\xB0\x40"), format!("{F}@"));
    assert_eq!(decode_euc_kr(b"\x80\xFF"), format!("{F}{F}"));
}

#[test]
fn big5() {
    assert_eq!(decode_big5(b"\xA4\x40"), "\u{4E00}");
    assert_eq!(decode_big5(b"\xA4\xE9\xA5\xBB\xBB\x79"), "日本語");
    // Pointers that produce two code points.
    assert_eq!(decode_big5(b"\x88\x62"), "\u{CA}\u{304}");
    assert_eq!(decode_big5(b"\x88\x64"), "\u{CA}\u{30C}");
    assert_eq!(decode_big5(b"\x88\xA3"), "\u{EA}\u{304}");
    assert_eq!(decode_big5(b"\x88\xA5"), "\u{EA}\u{30C}");
    // A code point above U+FFFF.
    assert_eq!(decode_big5(b"\x87\x45"), "\u{27267}");
    assert_eq!(decode_big5(b"\x81"), F);
    assert_eq!(decode_big5(b"\xA4 b"), format!("{F} b"));
    assert_eq!(decode_big5(b"\xA4\x7F"), format!("{F}\u{7F}"));
    assert_eq!(decode_big5(b"\xA4\x80"), F);
    assert_eq!(decode_big5(b"\x80\xFF"), format!("{F}{F}"));
}

#[test]
fn gb18030_and_gbk() {
    assert_eq!(decode_gb18030(b"\xB0\xA1"), "\u{554A}");
    assert_eq!(decode_gb18030(b"\x81\x40"), "\u{4E02}");
    assert_eq!(decode_gb18030(b"\xA3\xA1"), "\u{FF01}");
    assert_eq!(decode_gb18030(b"\x80\xFF"), format!("\u{20AC}{F}"));
    // Four-byte sequences and the ranges index.
    assert_eq!(decode_gb18030(b"\x81\x30\x81\x30"), "\u{80}");
    assert_eq!(decode_gb18030(b"\x81\x30\x81\x31"), "\u{81}");
    assert_eq!(decode_gb18030(b"\x84\x31\xA4\x39"), "\u{FFFF}");
    assert_eq!(decode_gb18030(b"\x90\x30\x81\x30"), "\u{10000}");
    assert_eq!(decode_gb18030(b"\xE3\x32\x9A\x35"), "\u{10FFFF}");
    // Pointer 39420 is in the gap: error. 0xE3 0x32 0x9A 0x36 is past the last code point.
    assert_eq!(decode_gb18030(b"\x84\x31\xA5\x30"), F);
    assert_eq!(decode_gb18030(b"\xE3\x32\x9A\x36"), F);
    // Pointer 7457 is U+E7C7.
    assert_eq!(decode_gb18030(b"\x81\x35\xF4\x37"), "\u{E7C7}");
    // Malformed: the bytes after the first are decoded again.
    assert_eq!(decode_gb18030(b"\x81\x30\x41"), format!("{F}0A"));
    assert_eq!(decode_gb18030(b"\x81\x30\x81\x41"), format!("{F}0\u{4E04}"));
    assert_eq!(
        decode_gb18030(b"\x81\x30\x81\x30\x81"),
        format!("\u{80}{F}")
    );
    assert_eq!(decode_gb18030(b"\x81"), F);
    assert_eq!(decode_gb18030(b"\x81\x30"), F);
    assert_eq!(decode_gb18030(b"\x81\x30\x81"), F);
    assert_eq!(decode_gb18030(b"\xA3\x7F"), format!("{F}\u{7F}"));
    assert_eq!(decode_gb18030(b"\xFF"), F);
    // GBK is the same decoder.
    let (text, enc) = decode(b"<meta charset=gbk>\xB0\xA1");
    assert_eq!(enc, Encoding::Gbk);
    assert_eq!(text, "<meta charset=gbk>\u{554A}");
    let (text, enc) = decode(b"<meta charset=gb18030>\x81\x30\x81\x30");
    assert_eq!(enc, Encoding::Gb18030);
    assert!(text.ends_with('\u{80}'));
}

#[test]
fn iso_2022_jp() {
    assert_eq!(decode_iso_2022_jp(b"a\x1B$B$\"\x1B(Bb"), "a\u{3042}b");
    assert_eq!(decode_iso_2022_jp(b"\x1B$B$\"$$"), "\u{3042}\u{3044}");
    assert_eq!(decode_iso_2022_jp(b"\x1B$@$\""), "\u{3042}");
    assert_eq!(decode_iso_2022_jp(b"\x1B(J\\~a"), "\u{A5}\u{203E}a");
    assert_eq!(decode_iso_2022_jp(b"\x1B(I1_"), "\u{FF71}\u{FF9F}");
    // Switching back to ASCII.
    assert_eq!(decode_iso_2022_jp(b"\x1B(J\\\x1B(B\\"), "\u{A5}\\");
    // Invalid bytes.
    assert_eq!(decode_iso_2022_jp(b"\x0E\x0F\x80"), format!("{F}{F}{F}"));
    assert_eq!(decode_iso_2022_jp(b"\x1B(I "), F); // 0x20 is not katakana
    assert_eq!(
        decode_iso_2022_jp(b"\x1B$B $\""),
        format!("{F}\u{3042}") // 0x20 is not a lead byte
    );
    assert_eq!(decode_iso_2022_jp(b"\x1B$B\x22\x2F"), F); // unmapped pointer
    // Truncated pair at the end.
    assert_eq!(decode_iso_2022_jp(b"\x1B$B$"), F);
    // A bad trail byte is consumed; an ESC in trail position is an error and starts an escape.
    assert_eq!(decode_iso_2022_jp(b"\x1B$B$ $\""), format!("{F}\u{3042}"));
    assert_eq!(decode_iso_2022_jp(b"\x1B$B$\x1B(Bx"), format!("{F}x"));
    // Unknown escape sequences: the bytes after ESC are decoded again.
    assert_eq!(decode_iso_2022_jp(b"\x1B(Xa"), format!("{F}(Xa"));
    assert_eq!(decode_iso_2022_jp(b"\x1B$(D"), format!("{F}$(D"));
    assert_eq!(decode_iso_2022_jp(b"\x1Ba"), format!("{F}a"));
    assert_eq!(decode_iso_2022_jp(b"\x1B\x1Ba"), format!("{F}{F}a"));
    // The escape is cut off by the end of the input.
    assert_eq!(decode_iso_2022_jp(b"a\x1B"), format!("a{F}"));
    assert_eq!(decode_iso_2022_jp(b"a\x1B$"), format!("a{F}$"));
    assert_eq!(decode_iso_2022_jp(b"a\x1B("), format!("a{F}("));
    // The output flag: two escapes in a row (nothing output in between) are an error from the
    // second one on; any output in between resets it.
    assert_eq!(decode_iso_2022_jp(b"\x1B(B\x1B(B"), F);
    assert_eq!(decode_iso_2022_jp(b"\x1B(B\x1B(B\x1B(B"), format!("{F}{F}"));
    assert_eq!(decode_iso_2022_jp(b"\x1B(Ba\x1B(B"), "a");
    assert_eq!(decode_iso_2022_jp(b"\x1B$B\x1B(B"), F);
    assert_eq!(
        decode_iso_2022_jp(b"\x1B$B$\"\x1B(B\x1B(J"),
        format!("\u{3042}{F}")
    );
    // The output state is restored after a failed escape.
    assert_eq!(
        decode_iso_2022_jp(b"\x1B(J\x1B(Xa\\"),
        format!("{F}(Xa\u{A5}")
    );
}

#[test]
fn replacement_and_x_user_defined() {
    assert_eq!(decode_replacement(b""), "");
    assert_eq!(decode_replacement(b"abc\xFF"), F);
    assert_eq!(decode_replacement(b"\0"), F);
    assert_eq!(
        decode_x_user_defined(b"a\x7F\x80\xFF"),
        "a\u{7F}\u{F780}\u{F7FF}"
    );
    for label in [
        "iso-2022-kr",
        "hz-gb-2312",
        "csiso2022kr",
        "iso-2022-cn",
        "iso-2022-cn-ext",
    ] {
        let doc = format!("<meta charset={label}>hello");
        let (text, enc) = decode(doc.as_bytes());
        assert_eq!((text.as_str(), enc), (F, Encoding::Replacement), "{label}");
    }
    // The prescan maps x-user-defined to windows-1252 (HTML 13.2.3.2); the label itself is
    // still x-user-defined.
    assert_eq!(
        Encoding::from_label("x-user-defined"),
        Some(Encoding::XUserDefined)
    );
    let (text, enc) = decode(b"<meta charset=x-user-defined>\x80\xFF");
    assert_eq!(enc, Encoding::Windows1252);
    assert!(text.ends_with("\u{20AC}\u{FF}"));
    let (text, enc) =
        decode(b"<meta http-equiv=content-type content=\"text/html; charset=x-user-defined\">\x80");
    assert_eq!(enc, Encoding::Windows1252);
    assert!(text.ends_with('\u{20AC}'));
    // A BOM-less direct decode keeps x-user-defined.
    assert_eq!(Encoding::XUserDefined.name(), "x-user-defined");
}

#[test]
fn meta_prescan_selects_multi_byte_encodings() {
    for (doc, enc, tail) in [
        (
            &b"<meta charset=\"shift_jis\">\x82\xA0"[..],
            Encoding::ShiftJis,
            "\u{3042}",
        ),
        (b"<meta charset=EUC-JP>\xA4\xA2", Encoding::EucJp, "\u{3042}"),
        (b"<meta charset=euc-kr>\xB0\xA1", Encoding::EucKr, "\u{AC00}"),
        (b"<meta charset=big5>\xA4\x40", Encoding::Big5, "\u{4E00}"),
        (
            b"<meta charset=iso-2022-jp>\x1B$B$\"\x1B(B",
            Encoding::Iso2022Jp,
            "\u{3042}",
        ),
        (
            b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=Windows-31J\">\x82\xA0",
            Encoding::ShiftJis,
            "\u{3042}",
        ),
    ] {
        let (text, got) = decode(doc);
        assert_eq!(got, enc);
        assert!(text.ends_with(tail), "{enc:?}: {text:?}");
    }
    // A BOM still wins over the meta.
    let (_, enc) = decode(b"\xEF\xBB\xBF<meta charset=shift_jis>");
    assert_eq!(enc, Encoding::Utf8);
}

#[test]
fn every_label_of_the_standard_is_recognised() {
    assert!(t::ALL_LABELS.len() > 200);
    for &(label, name) in t::ALL_LABELS {
        for l in [
            label.to_owned(),
            label.to_ascii_uppercase(),
            format!(" \t{label}\n"),
        ] {
            let e = Encoding::from_label(&l);
            assert_eq!(e.map(Encoding::name), Some(name), "{l:?}");
        }
    }
    for &(name, labels) in t::LABELS {
        for l in labels {
            assert_eq!(Encoding::from_label(l).map(Encoding::name), Some(name));
        }
    }
}

/// Every decoder on every one- and two-byte input and on all three- and four-byte inputs over
/// the interesting byte values: no panic, output within 3 bytes per input byte, and a trailing
/// newline is always decoded as itself (so a failed sequence resumes at the right byte).
#[test]
fn short_inputs_never_panic_and_resume() {
    type Dec = fn(&[u8]) -> String;
    let decoders: [(&str, Dec, bool); 6] = [
        ("gb18030", decode_gb18030, true),
        ("big5", decode_big5, true),
        ("euc-jp", decode_euc_jp, true),
        ("shift_jis", decode_shift_jis, true),
        ("euc-kr", decode_euc_kr, true),
        ("iso-2022-jp", decode_iso_2022_jp, false),
    ];
    let sample: [u8; 31] = [
        0x00, 0x0A, 0x0E, 0x1B, 0x21, 0x24, 0x28, 0x2F, 0x30, 0x39, 0x40, 0x41, 0x42, 0x49, 0x4A,
        0x5C, 0x7E, 0x7F, 0x80, 0x81, 0x8E, 0x8F, 0x90, 0xA0, 0xA1, 0xDF, 0xE0, 0xFC, 0xFD, 0xFE,
        0xFF,
    ];
    for (name, f, newline_always_survives) in decoders {
        let check = |input: &[u8]| {
            let text = f(input);
            assert!(text.len() <= input.len() * 3, "{name} {input:02X?}");
            if newline_always_survives {
                let mut with_nl = input.to_vec();
                with_nl.push(b'\n');
                assert!(f(&with_nl).ends_with('\n'), "{name} {input:02X?}");
            }
        };
        for a in 0..=255u8 {
            check(&[a]);
            for b in 0..=255u8 {
                check(&[a, b]);
            }
        }
        for &a in &sample {
            for &b in &sample {
                for &c in &sample {
                    check(&[a, b, c]);
                    for &d in &sample {
                        check(&[a, b, c, d]);
                    }
                }
            }
        }
    }
}

#[test]
fn hostile_input_is_linear() {
    // Pathological inputs of 1 MiB per decoder (a quadratic step back would take minutes).
    let n = 1 << 20;
    let cycle = |pattern: &[u8]| -> Vec<u8> { pattern.iter().copied().cycle().take(n).collect() };
    let inputs = [
        vec![0x1B; n],
        cycle(&[0x1B, b'(', b'X']),
        cycle(&[0x81, 0x30, 0x81, 0x41]),
        vec![0x8F; n],
        cycle(&[0x1B, b'$', b'B', 0x24]),
    ];
    for input in &inputs {
        for f in [
            decode_gb18030,
            decode_big5,
            decode_euc_jp,
            decode_shift_jis,
            decode_euc_kr,
            decode_iso_2022_jp,
            decode_replacement,
            decode_x_user_defined,
        ] {
            assert!(f(input).len() <= n * 3);
        }
    }
}
