//! `background-size`, `-position`, `-repeat`, `-origin`, `-clip` and the `background`
//! shorthand's parts for them (CSS Backgrounds 3 §3).

use lode_css::*;
use lode_dom::{Attribute, Document};

fn one(decl: &str) -> ComputedStyle {
    let mut d = Document::new();
    let root = d.root();
    let html = d.create_element("html", vec![]);
    d.append_child(root, html).unwrap();
    let body = d.create_element("body", vec![]);
    d.append_child(html, body).unwrap();
    let div = d.create_element("div", vec![Attribute::new("style", decl)]);
    d.append_child(body, div).unwrap();
    compute_styles(&d, &[]).get(div).unwrap().clone()
}

use BackgroundBox::{BorderBox, ContentBox, PaddingBox};
use BackgroundRepeatStyle::{NoRepeat, Repeat, Round, Space};
use BackgroundSizeDim::{Auto, Percent, Px};

fn layer(s: &ComputedStyle, i: usize) -> BackgroundLayerStyle {
    s.background_layers[i]
}

fn pos(x_percent: f32, x_px: f32, y_percent: f32, y_px: f32) -> GradientPoint {
    GradientPoint {
        x_percent,
        x_px,
        y_percent,
        y_px,
    }
}

#[test]
fn initial_values() {
    let s = one("background-image: linear-gradient(red, blue)");
    assert_eq!(s.background_layers.len(), 1);
    let l = layer(&s, 0);
    assert!(l.has_image);
    assert_eq!(l.size, BackgroundSize::Dims(Auto, Auto));
    assert_eq!(l.position, pos(0.0, 0.0, 0.0, 0.0));
    assert_eq!(
        l.repeat,
        BackgroundRepeat {
            x: Repeat,
            y: Repeat
        }
    );
    assert_eq!((l.origin, l.clip), (PaddingBox, BorderBox));
    assert_eq!(s.background_color_clip, BorderBox);
    // No image at all still has one (image-less) layer.
    let s = one("color: red");
    assert_eq!(s.background_layers.len(), 1);
    assert!(!layer(&s, 0).has_image);
}

#[test]
fn background_size_values() {
    let size = |v: &str| layer(&one(&format!("background-size: {v}")), 0).size;
    assert_eq!(size("cover"), BackgroundSize::Cover);
    assert_eq!(size("CONTAIN"), BackgroundSize::Contain);
    assert_eq!(size("auto"), BackgroundSize::Dims(Auto, Auto));
    assert_eq!(size("20px"), BackgroundSize::Dims(Px(20.0), Auto));
    assert_eq!(size("50% auto"), BackgroundSize::Dims(Percent(50.0), Auto));
    assert_eq!(size("auto 3em"), BackgroundSize::Dims(Auto, Px(48.0)));
    assert_eq!(size("0 0"), BackgroundSize::Dims(Px(0.0), Px(0.0)));
    // Invalid: negative, too many values, keywords combined, calc, junk.
    for bad in [
        "-1px",
        "10px -5%",
        "1px 2px 3px",
        "cover cover",
        "cover 10px",
        "10px contain",
        "calc(1px + 2px)",
        "foo",
        "10",
        "",
        "10px,",
    ] {
        let s = one(&format!("background-size: 7px; background-size: {bad}"));
        assert_eq!(
            layer(&s, 0).size,
            BackgroundSize::Dims(Px(7.0), Auto),
            "{bad}"
        );
    }
}

#[test]
fn background_position_values() {
    let at = |v: &str| layer(&one(&format!("background-position: {v}")), 0).position;
    assert_eq!(at("10px 20%"), pos(0.0, 10.0, 20.0, 0.0));
    assert_eq!(at("right 10px bottom 5px"), pos(100.0, -10.0, 100.0, -5.0));
    assert_eq!(at("center"), pos(50.0, 0.0, 50.0, 0.0));
    assert_eq!(at("bottom"), pos(50.0, 0.0, 100.0, 0.0));
    assert_eq!(at("top left"), pos(0.0, 0.0, 0.0, 0.0));
    assert_eq!(at("left 25%"), pos(0.0, 0.0, 25.0, 0.0));
    assert_eq!(at("right 20% top"), pos(80.0, 0.0, 0.0, 0.0));
    for bad in [
        "left right",
        "top bottom",
        "1px 2px 3px",
        "10px 20px 30px 40px 50px",
        "red",
    ] {
        let s = one(&format!(
            "background-position: 1px 2px; background-position: {bad}"
        ));
        assert_eq!(layer(&s, 0).position, pos(0.0, 1.0, 0.0, 2.0), "{bad}");
    }
}

#[test]
fn background_position_longhands() {
    let s = one("background-position-x: right 10px; background-position-y: 30%");
    assert_eq!(layer(&s, 0).position, pos(100.0, -10.0, 30.0, 0.0));
    let s = one("background-position-x: center; background-position-y: bottom 4px");
    assert_eq!(layer(&s, 0).position, pos(50.0, 0.0, 100.0, -4.0));
    // The shorthand sets both; a later longhand overrides one axis.
    let s = one("background-position: 1px 2px; background-position-y: 9px");
    assert_eq!(layer(&s, 0).position, pos(0.0, 1.0, 0.0, 9.0));
    // An axis keyword of the other axis is invalid.
    let s = one("background-position-x: top");
    assert_eq!(layer(&s, 0).position, pos(0.0, 0.0, 0.0, 0.0));
    let s = one("background-position-y: left");
    assert_eq!(layer(&s, 0).position, pos(0.0, 0.0, 0.0, 0.0));
    let s = one("background-position-x: 1px 2px 3px");
    assert_eq!(layer(&s, 0).position, pos(0.0, 0.0, 0.0, 0.0));
}

#[test]
fn background_repeat_values() {
    let rep = |v: &str| layer(&one(&format!("background-repeat: {v}")), 0).repeat;
    let r = |x, y| BackgroundRepeat { x, y };
    assert_eq!(rep("repeat-x"), r(Repeat, NoRepeat));
    assert_eq!(rep("repeat-y"), r(NoRepeat, Repeat));
    assert_eq!(rep("no-repeat"), r(NoRepeat, NoRepeat));
    assert_eq!(rep("space"), r(Space, Space));
    assert_eq!(rep("round"), r(Round, Round));
    assert_eq!(rep("space round"), r(Space, Round));
    assert_eq!(rep("NO-REPEAT repeat"), r(NoRepeat, Repeat));
    for bad in [
        "repeat-x repeat",
        "repeat repeat-y",
        "repeat repeat repeat",
        "stretch",
        "1px",
    ] {
        let s = one(&format!(
            "background-repeat: round; background-repeat: {bad}"
        ));
        assert_eq!(layer(&s, 0).repeat, r(Round, Round), "{bad}");
    }
}

#[test]
fn background_origin_and_clip() {
    let s = one("background-origin: content-box; background-clip: padding-box");
    assert_eq!(layer(&s, 0).origin, ContentBox);
    assert_eq!(layer(&s, 0).clip, PaddingBox);
    assert_eq!(s.background_color_clip, PaddingBox);
    for bad in ["margin-box", "content-box padding-box", "10px", "text"] {
        let s = one(&format!(
            "background-clip: content-box; background-clip: {bad}"
        ));
        assert_eq!(layer(&s, 0).clip, ContentBox, "{bad}");
        let s = one(&format!(
            "background-origin: content-box; background-origin: {bad}"
        ));
        assert_eq!(layer(&s, 0).origin, ContentBox, "{bad}");
    }
}

#[test]
fn shorthand_components() {
    let s =
        one("background: linear-gradient(red, blue) 10px 20px / 50% 30px space round content-box");
    let l = layer(&s, 0);
    assert!(l.has_image);
    assert_eq!(l.position, pos(0.0, 10.0, 0.0, 20.0));
    assert_eq!(l.size, BackgroundSize::Dims(Percent(50.0), Px(30.0)));
    assert_eq!(l.repeat, BackgroundRepeat { x: Space, y: Round });
    // One box keyword sets both.
    assert_eq!((l.origin, l.clip), (ContentBox, ContentBox));
    // Two set origin then clip.
    let s = one("background: padding-box content-box linear-gradient(red, blue) no-repeat");
    assert_eq!(
        (layer(&s, 0).origin, layer(&s, 0).clip),
        (PaddingBox, ContentBox)
    );
    // Keywords, a colour and a size without spaces around the slash.
    let s = one("background: #00f right 5px bottom 6px/cover repeat-x linear-gradient(red, blue)");
    let l = layer(&s, 0);
    assert_eq!(l.position, pos(100.0, -5.0, 100.0, -6.0));
    assert_eq!(l.size, BackgroundSize::Cover);
    assert_eq!(
        l.repeat,
        BackgroundRepeat {
            x: Repeat,
            y: NoRepeat
        }
    );
    assert_eq!(s.background_color, Color::rgb(0, 0, 255));
    // Not given: the longhands reset.
    let s = one(
        "background-size: 5px; background-repeat: no-repeat; background-position: 3px 3px; \
         background-origin: content-box; background: linear-gradient(red, blue)",
    );
    let l = layer(&s, 0);
    assert_eq!(l.size, BackgroundSize::Dims(Auto, Auto));
    assert_eq!(
        l.repeat,
        BackgroundRepeat {
            x: Repeat,
            y: Repeat
        }
    );
    assert_eq!(l.position, pos(0.0, 0.0, 0.0, 0.0));
    assert_eq!(l.origin, PaddingBox);
    // Attachment keywords parse and are ignored.
    assert!(layer(&one("background: fixed linear-gradient(red, blue)"), 0).has_image);
}

#[test]
fn shorthand_invalid_forms() {
    let ok = "background: linear-gradient(red, blue) no-repeat";
    for bad in [
        "linear-gradient(red, blue) / 10px",
        "/ 10px",
        "0 0 / 10px 10px 10px",
        "0 0 / -5px",
        "repeat-x no-repeat",
        "no-repeat space repeat",
        "content-box padding-box border-box",
        "linear-gradient(red, blue) linear-gradient(red, blue)",
        "0 0 0 0 0 linear-gradient(red, blue)",
        "left 5px 5px 5px top 5px",
        "linear-gradient(red, blue) 0 0 10px",
        "red blue",
        "linear-gradient(red, blue),",
        "red, linear-gradient(red, blue)",
        "10px /",
    ] {
        let s = one(&format!("{ok}; background: {bad}"));
        assert_eq!(
            layer(&s, 0).repeat,
            BackgroundRepeat {
                x: NoRepeat,
                y: NoRepeat
            },
            "{bad}"
        );
        assert_eq!(s.background_image.len(), 1, "{bad}");
    }
}

#[test]
fn layer_lists_repeat_and_truncate() {
    // Fewer values than layers repeat; more are truncated.
    let s = one(
        "background-image: linear-gradient(red, blue), none, linear-gradient(blue, red), none, \
         linear-gradient(red, red); \
         background-size: 10px, 20px; background-repeat: no-repeat, repeat-x, repeat-y; \
         background-clip: content-box",
    );
    assert_eq!(s.background_layers.len(), 5);
    assert_eq!(s.background_image.len(), 3);
    let has: Vec<bool> = s.background_layers.iter().map(|l| l.has_image).collect();
    assert_eq!(has, [true, false, true, false, true]);
    let widths: Vec<_> = s.background_layers.iter().map(|l| l.size).collect();
    let sz = |w| BackgroundSize::Dims(Px(w), Auto);
    assert_eq!(widths, [sz(10.0), sz(20.0), sz(10.0), sz(20.0), sz(10.0)]);
    let reps: Vec<_> = s.background_layers.iter().map(|l| l.repeat).collect();
    let r = |x, y| BackgroundRepeat { x, y };
    assert_eq!(
        reps,
        [
            r(NoRepeat, NoRepeat),
            r(Repeat, NoRepeat),
            r(NoRepeat, Repeat),
            r(NoRepeat, NoRepeat),
            r(Repeat, NoRepeat)
        ]
    );
    assert!(s.background_layers.iter().all(|l| l.clip == ContentBox));
    // More values than layers: the extras are unused.
    let s = one("background-image: linear-gradient(red, blue); background-size: 1px, 2px, 3px");
    assert_eq!(s.background_layers.len(), 1);
    assert_eq!(layer(&s, 0).size, sz(1.0));
    // The colour is clipped like the last layer.
    let s = one(
        "background-image: linear-gradient(red, blue), linear-gradient(red, blue); \
         background-clip: content-box, padding-box",
    );
    assert_eq!(s.background_color_clip, PaddingBox);
    let s = one(
        "background-image: linear-gradient(red, blue), linear-gradient(red, blue), none; \
         background-clip: content-box, padding-box",
    );
    assert_eq!(s.background_color_clip, ContentBox);
}

#[test]
fn shorthand_layer_lists() {
    let s = one(
        "background: linear-gradient(red, blue) 0 0 / 10px no-repeat, \
         linear-gradient(blue, red) right bottom / 50% 20px content-box, #fff",
    );
    // The colour-only last layer is a layer without an image.
    assert_eq!(s.background_layers.len(), 3);
    assert_eq!(s.background_image.len(), 2);
    assert!(!layer(&s, 2).has_image);
    assert_eq!(layer(&s, 1).position, pos(100.0, 0.0, 100.0, 0.0));
    assert_eq!(
        layer(&s, 1).size,
        BackgroundSize::Dims(Percent(50.0), Px(20.0))
    );
    assert_eq!(layer(&s, 1).clip, ContentBox);
    assert_eq!(layer(&s, 0).clip, BorderBox);
    assert_eq!(s.background_color, Color::rgb(255, 255, 255));
    // url() layers keep their place but have no image.
    let s = one("background: url(a.png) 0 0 / 5px, linear-gradient(red, blue) 0 0 / 9px");
    assert_eq!(s.background_layers.len(), 2);
    assert!(!layer(&s, 0).has_image);
    assert_eq!(layer(&s, 1).size, BackgroundSize::Dims(Px(9.0), Auto));
    // At most 16 layers.
    let many = vec!["linear-gradient(red, blue)"; 17].join(",");
    let s = one(&format!("background: {many}"));
    assert!(s.background_image.is_empty());
    let many = vec!["10px"; 17].join(",");
    let s = one(&format!(
        "background-image: linear-gradient(red, blue); background-size: {many}"
    ));
    assert_eq!(layer(&s, 0).size, BackgroundSize::Dims(Auto, Auto));
}

#[test]
fn css_wide_keywords_and_inheritance() {
    let mut d = Document::new();
    let root = d.root();
    let html = d.create_element("html", vec![]);
    d.append_child(root, html).unwrap();
    let outer = d.create_element(
        "div",
        vec![Attribute::new(
            "style",
            "background: none, linear-gradient(red, blue) 5px 6px / 7px 8px no-repeat content-box",
        )],
    );
    d.append_child(html, outer).unwrap();
    let inner = d.create_element(
        "p",
        vec![Attribute::new(
            "style",
            "background-image: inherit; background-size: inherit; background-position: inherit; \
             background-repeat: inherit; background-origin: inherit; background-clip: inherit",
        )],
    );
    d.append_child(outer, inner).unwrap();
    let plain = d.create_element("p", vec![]);
    d.append_child(outer, plain).unwrap();
    let st = compute_styles(&d, &[]);
    let (o, i, p) = (
        st.get(outer).unwrap(),
        st.get(inner).unwrap(),
        st.get(plain).unwrap(),
    );
    assert_eq!(o.background_layers.len(), 2);
    assert_eq!(i.background_layers, o.background_layers);
    assert_eq!(i.background_image, o.background_image);
    // Not inherited by default.
    assert!(p.background_image.is_empty());
    assert_eq!(p.background_layers.len(), 1);
    // `initial` resets.
    let s = one("background-size: 5px; background-size: initial; background-clip: initial");
    assert_eq!(layer(&s, 0).size, BackgroundSize::Dims(Auto, Auto));
}

#[test]
fn em_and_custom_properties() {
    let s = one("font-size: 10px; background-size: 2em 50%; background-position: 1em 2em");
    assert_eq!(
        layer(&s, 0).size,
        BackgroundSize::Dims(Px(20.0), Percent(50.0))
    );
    assert_eq!(layer(&s, 0).position, pos(0.0, 10.0, 0.0, 20.0));
    let s =
        one("--s: 30px; background-size: var(--s) var(--s); background-repeat: var(--r, space)");
    assert_eq!(layer(&s, 0).size, BackgroundSize::Dims(Px(30.0), Px(30.0)));
    assert_eq!(layer(&s, 0).repeat, BackgroundRepeat { x: Space, y: Space });
    let s = one("--bg: linear-gradient(red, blue) 3px 4px / 5px no-repeat; background: var(--bg)");
    assert_eq!(layer(&s, 0).size, BackgroundSize::Dims(Px(5.0), Auto));
    assert_eq!(layer(&s, 0).position, pos(0.0, 3.0, 0.0, 4.0));
}

#[test]
fn reported_by_supports() {
    let red = |q: &str| {
        let mut d = Document::new();
        let root = d.root();
        let html = d.create_element("html", vec![]);
        d.append_child(root, html).unwrap();
        let p = d.create_element("p", vec![]);
        d.append_child(html, p).unwrap();
        let s = parse_stylesheet(
            &format!("p {{ color: blue }} @supports {q} {{ p {{ color: red }} }}"),
            Origin::Author,
        );
        compute_styles(&d, &[&s]).get(p).unwrap().color == Color::rgb(255, 0, 0)
    };
    for ok in [
        "(background-size: cover)",
        "(background-size: 10px 20px)",
        "(background-position: right 10px top 5px)",
        "(background-position-x: 10px)",
        "(background-position-y: bottom)",
        "(background-repeat: space round)",
        "(background-origin: content-box)",
        "(background-clip: padding-box)",
        "(background: linear-gradient(red, blue) 0 0 / 10px no-repeat padding-box)",
    ] {
        assert!(red(ok), "{ok}");
    }
    for bad in [
        "(background-size: -1px)",
        "(background-position: left right)",
        "(background-repeat: repeat-x repeat)",
        "(background-clip: margin-box)",
        "(background: 0 0 / 10px 10px 10px)",
    ] {
        assert!(!red(bad), "{bad}");
    }
}

fn urls(s: &ComputedStyle) -> Vec<Option<String>> {
    s.background_urls
        .iter()
        .map(|u| u.as_deref().map(str::to_string))
        .collect()
}

#[test]
fn url_background_images() {
    let a = |s: &str| Some(s.to_string());
    // Unquoted, quoted (both kinds), upper case function name, spaces inside.
    for decl in [
        "background-image: url(a.png)",
        "background-image: url( a.png )",
        "background-image: url(\"a.png\")",
        "background-image: url( 'a.png' )",
        "background-image: URL(a.png)",
        "background: url(a.png) no-repeat",
    ] {
        let s = one(decl);
        assert_eq!(urls(&s), vec![a("a.png")], "{decl}");
        assert!(!layer(&s, 0).has_image, "{decl}");
        assert!(s.background_image.is_empty(), "{decl}");
    }
    // Escapes are decoded.
    assert_eq!(
        urls(&one("background-image: url(a\\ b.png)")),
        vec![a("a b.png")]
    );
    assert_eq!(
        urls(&one("background-image: url(\"a\\\"b\\41 .png\")")),
        vec![a("a\"bA.png")]
    );
    // Data URLs.
    assert_eq!(
        urls(&one("background-image: url(data:image/png;base64,AAA+/=)")),
        vec![a("data:image/png;base64,AAA+/=")]
    );
}

#[test]
fn url_layers_mix_with_gradients_and_none() {
    let s = one(
        "background-image: url(a.png), linear-gradient(red, blue), none, url('b.png');\
         background-size: 5px, 6px, 7px, 8px",
    );
    assert_eq!(s.background_layers.len(), 4);
    assert_eq!(
        urls(&s),
        vec![
            Some("a.png".to_string()),
            None,
            None,
            Some("b.png".to_string())
        ]
    );
    let has: Vec<bool> = s.background_layers.iter().map(|l| l.has_image).collect();
    assert_eq!(has, [false, true, false, false]);
    assert_eq!(s.background_image.len(), 1);
    assert_eq!(layer(&s, 3).size, BackgroundSize::Dims(Px(8.0), Auto));
    // The shorthand keeps the order too, and the colour.
    let s = one("background: url(a.png) 0 0 / 5px, linear-gradient(red, blue) 0 0 / 9px #fff");
    assert_eq!(urls(&s), vec![Some("a.png".to_string()), None]);
    assert_eq!(s.background_color, Color::rgb(255, 255, 255));
}

#[test]
fn invalid_url_values_are_rejected() {
    for decl in [
        "background-image: url()",
        "background-image: url(\"\")",
        "background-image: url(\"a.png\" x)",
        "background-image: url(a.png) url(b.png)",
        "background-image: url(a.png) red",
        "background-image: url(a b.png)",
        "background-image: url(a.png),",
        "background: url(a.png) url(b.png)",
        "background: url() no-repeat",
        "background: url(\"a\" x) no-repeat",
    ] {
        let s = one(&format!(
            "background-image: linear-gradient(red, blue); {decl}"
        ));
        // The invalid declaration is dropped, so the earlier gradient stays.
        assert!(
            urls(&s).iter().all(Option::is_none),
            "{decl}: {:?}",
            urls(&s)
        );
        assert_eq!(s.background_image.len(), 1, "{decl}");
    }
    // A too long URL is invalid.
    let long = "a".repeat(9000);
    let s = one(&format!("background-image: url({long})"));
    assert!(urls(&s).iter().all(Option::is_none));
}

#[test]
fn url_values_reset_and_mask_image_stays_invalid() {
    let s = one("background-image: url(a.png); background-image: none");
    assert!(urls(&s).iter().all(Option::is_none));
    let s = one("background-image: url(a.png); background-image: initial");
    assert!(urls(&s).iter().all(Option::is_none));
    let s = one("mask-image: url(a.png)");
    assert!(s.mask.is_empty());
}
