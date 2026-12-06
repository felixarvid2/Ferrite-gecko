//! End to end: `font-synthesis` controls the synthesized bold (serif and monospace have no bold
//! face), the synthesized oblique and the synthesized small capitals. Real fonts, layout and
//! paint.

use lode_layout::{LayoutBox, Size};
use lode_text::{Family, FontContext, FontId, FontQuery};
use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn layout_tree(css: &str, body: &str) -> lode_layout::LayoutTree {
    let doc = lode_html::parse(&format!("<!DOCTYPE html><body>{body}"));
    let author = lode_css::parse_stylesheet(css, lode_css::Origin::Author);
    let styles = lode_css::compute_styles(&doc, &[lode_css::user_agent_stylesheet(), &author]);
    let fonts = FontContext::with_bundled_fonts();
    lode_layout::layout(
        &doc,
        &styles,
        &fonts,
        Size {
            width: 800.0,
            height: 600.0,
        },
    )
}

/// `(text, font, width, skew)` of every text fragment, in tree order.
fn fragments(css: &str, body: &str) -> Vec<(String, FontId, f32, f32)> {
    fn walk(b: &LayoutBox, out: &mut Vec<(String, FontId, f32, f32)>) {
        for l in &b.lines {
            for f in &l.fragments {
                out.push((f.text.clone(), f.font, f.width, f.skew));
            }
        }
        for c in &b.children {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    if let Some(r) = &layout_tree(css, body).root {
        walk(r, &mut out);
    }
    out
}

fn render(css: &str, body: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 400,
            height: 120,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &format!("<!DOCTYPE html><style>body{{margin:0;background:#fff}}{css}</style>{body}"),
        Url::parse("https://example.test/").unwrap(),
    );
    view.render()
}

/// Total darkness of a frame: the sum of `255 - red`.
fn ink(f: &Frame) -> u64 {
    f.rgba.chunks(4).map(|p| u64::from(255 - p[0])).sum()
}

/// Columns with any ink.
fn ink_columns(f: &Frame) -> (u32, u32) {
    let w = f.width as usize;
    let mut cols: Vec<u32> = Vec::new();
    for (i, p) in f.rgba.chunks(4).enumerate() {
        if p[0] < 160 {
            cols.push((i % w) as u32);
        }
    }
    (
        cols.iter().copied().min().unwrap_or(0),
        cols.iter().copied().max().unwrap_or(0),
    )
}

const BASE: &str = "p{margin:0;font-size:40px}";

#[test]
fn bold_serif_is_wider_and_darker_than_regular_serif() {
    let css = format!("{BASE}p{{font-family:serif}}");
    let bold_css = format!("{css}p{{font-weight:bold}}");
    let body = "<p>Hamburg";
    let reg = fragments(&css, body);
    let bold = fragments(&bold_css, body);
    assert_eq!(reg.len(), 1);
    assert_eq!(bold.len(), 1);
    // A synthetic bold face: another id with the same glyphs, widened advances.
    assert_ne!(reg[0].1, bold[0].1);
    let extra = lode_text::synthetic_bold_extra(40.0);
    let n = "Hamburg".chars().count() as f32;
    assert!(
        (bold[0].2 - reg[0].2 - n * extra).abs() < 0.01,
        "{} {} {extra}",
        bold[0].2,
        reg[0].2
    );
    let (fr, fb) = (render(&css, body), render(&bold_css, body));
    assert!(
        ink(&fb) > ink(&fr) + ink(&fr) / 10,
        "{} {}",
        ink(&fb),
        ink(&fr)
    );
    let (rr, bb) = (ink_columns(&fr), ink_columns(&fb));
    assert!(bb.1 > rr.1, "{rr:?} {bb:?}");
    // The painted ink stays within the laid out width.
    assert!(
        f64::from(bb.1) <= f64::from(bold[0].2) + 1.0,
        "{bb:?} {}",
        bold[0].2
    );
}

#[test]
fn bold_monospace_is_synthesized_and_keeps_a_fixed_pitch() {
    let css = format!("{BASE}p{{font-family:monospace}}");
    let reg = fragments(&css, "<p>iiiiWWWW");
    let bold = fragments(&format!("{css}p{{font-weight:700}}"), "<p>iiiiWWWW");
    assert_ne!(reg[0].1, bold[0].1);
    assert!(bold[0].2 > reg[0].2);
    let extra = lode_text::synthetic_bold_extra(40.0);
    assert!((bold[0].2 - reg[0].2 - 8.0 * extra).abs() < 0.01);
    // Weight below 600 is not bold.
    let semi = fragments(&format!("{css}p{{font-weight:500}}"), "<p>iiiiWWWW");
    assert_eq!(semi[0].1, reg[0].1);
    assert_eq!(semi[0].2, reg[0].2);
}

#[test]
fn sans_bold_still_uses_the_real_bold_face() {
    let f = FontContext::with_bundled_fonts();
    let real = f.select(&FontQuery {
        family: Family::SansSerif,
        weight: 700,
        italic: false,
    });
    let want = f.shape(real, 40.0, "Hamburg").width;
    let css = format!("{BASE}p{{font-family:sans-serif;font-weight:bold}}");
    for synthesis in ["", "p{font-synthesis:none}", "p{font-synthesis:weight}"] {
        let got = fragments(&format!("{css}{synthesis}"), "<p>Hamburg");
        assert_eq!(got[0].1, real, "{synthesis}");
        assert!((got[0].2 - want).abs() < 0.01, "{synthesis}");
    }
    // Pixel identical with and without `font-synthesis: none`.
    assert_eq!(
        render(&css, "<p>Hamburg"),
        render(&format!("{css}p{{font-synthesis:none}}"), "<p>Hamburg")
    );
}

#[test]
fn font_synthesis_none_turns_each_synthesis_off() {
    // Bold.
    let serif = format!("{BASE}p{{font-family:serif}}");
    let plain = fragments(&serif, "<p>Hamburg");
    let bold_none = fragments(
        &format!("{serif}p{{font-weight:bold;font-synthesis:none}}"),
        "<p>Hamburg",
    );
    assert_eq!(bold_none[0].1, plain[0].1);
    assert_eq!(bold_none[0].2, plain[0].2);
    assert_eq!(
        render(
            &format!("{serif}p{{font-weight:bold;font-synthesis:none}}"),
            "<p>Hamburg"
        ),
        render(&serif, "<p>Hamburg")
    );
    // Oblique: no skew, identical pixels to upright text.
    let it = fragments(&format!("{BASE}p{{font-style:italic}}"), "<p>Hamburg");
    assert!(it[0].3 > 0.0);
    let it_none = fragments(
        &format!("{BASE}p{{font-style:italic;font-synthesis:none}}"),
        "<p>Hamburg",
    );
    assert_eq!(it_none[0].3, 0.0);
    assert_eq!(
        render(
            &format!("{BASE}p{{font-style:oblique 20deg;font-synthesis:none}}"),
            "<p>Hamburg"
        ),
        render(BASE, "<p>Hamburg")
    );
    // Small capitals: the text stays lowercase at full size.
    let caps = fragments(
        &format!("{BASE}p{{font-variant-caps:small-caps}}"),
        "<p>hamburg",
    );
    assert!(caps.iter().any(|f| f.0.contains('H')));
    let caps_none = fragments(
        &format!("{BASE}p{{font-variant-caps:small-caps;font-synthesis:none}}"),
        "<p>hamburg",
    );
    let lower = fragments(BASE, "<p>hamburg");
    assert_eq!(caps_none, lower);
}

#[test]
fn font_synthesis_keywords_allow_only_the_listed_syntheses() {
    let all = "font-family:serif;font-weight:bold;font-style:italic;font-variant-caps:small-caps";
    let get = |syn: &str| {
        fragments(
            &format!("{BASE}p{{{all};font-synthesis:{syn}}}"),
            "<p>hamburg",
        )
    };
    let plain = fragments(&format!("{BASE}p{{font-family:serif}}"), "<p>hamburg");
    let w = get("weight");
    assert!(w.iter().all(|f| f.1 != plain[0].1 && f.3 == 0.0));
    assert!(w.iter().all(|f| f.0 == "hamburg"));
    let s = get("style");
    assert!(s.iter().all(|f| f.1 == plain[0].1 && f.3 > 0.0));
    let c = get("small-caps");
    assert!(c.iter().all(|f| f.1 == plain[0].1 && f.3 == 0.0));
    assert!(c.iter().any(|f| f.0.contains('H')));
    // Longhands.
    let l = fragments(
        &format!("{BASE}p{{{all};font-synthesis-weight:none;font-synthesis-style:none}}"),
        "<p>hamburg",
    );
    assert!(l.iter().all(|f| f.1 == plain[0].1 && f.3 == 0.0));
    assert!(l.iter().any(|f| f.0.contains('H')));
}

#[test]
fn font_synthesis_is_inherited_and_can_be_switched_back_on() {
    let css = format!("{BASE}p{{font-family:serif;font-weight:bold;font-synthesis:none}}");
    let plain = fragments(&format!("{BASE}p{{font-family:serif}}"), "<p>x");
    let kid = fragments(&css, "<p>a<b>Hamburg</b>");
    assert!(kid.iter().all(|f| f.1 == plain[0].1));
    let on = fragments(
        &format!("{css}b{{font-synthesis-weight:auto}}"),
        "<p>a<b>Hamburg</b>",
    );
    assert_eq!(on[0].1, plain[0].1);
    assert_ne!(on[1].1, plain[0].1);
}

#[test]
fn invalid_font_synthesis_leaves_synthesis_on() {
    let css = format!("{BASE}p{{font-family:serif;font-weight:bold;font-synthesis:auto}}");
    let plain = fragments(&format!("{BASE}p{{font-family:serif}}"), "<p>Hamburg");
    let got = fragments(&css, "<p>Hamburg");
    assert_ne!(got[0].1, plain[0].1);
}
