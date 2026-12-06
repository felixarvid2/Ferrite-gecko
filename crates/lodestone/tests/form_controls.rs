//! Form controls, part 1 (rendering from attributes), end to end through the `lodestone` API:
//! intrinsic sizes and painted content, checked with pixels (a control's outline and its mark are
//! found by scanning for non-white pixels, so the checks do not depend on the font).

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(body: &str, w: u32, h: u32) -> (View, Frame) {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &format!("<!DOCTYPE html><style>body{{margin:0;background:#fff}}</style>{body}"),
        Url::parse("https://example.test/").unwrap(),
    );
    let f = view.render();
    (view, f)
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn is_white(p: [u8; 4]) -> bool {
    p[0] > 250 && p[1] > 250 && p[2] > 250
}

/// The bounding box `(x0, y0, x1, y1)` (exclusive end) of the non-white pixels.
fn bbox(f: &Frame) -> (u32, u32, u32, u32) {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..f.height {
        for x in 0..f.width {
            if !is_white(px(f, x, y)) {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    assert!(x1 > 0, "nothing was painted");
    (x0, y0, x1, y1)
}

fn size(body: &str) -> (u32, u32) {
    let (_v, f) = render(body, 700, 300);
    let (x0, y0, x1, y1) = bbox(&f);
    (x1 - x0, y1 - y0)
}

fn count_pixels(f: &Frame, pred: impl Fn([u8; 4]) -> bool) -> usize {
    (0..f.height)
        .flat_map(|y| (0..f.width).map(move |x| (x, y)))
        .filter(|&(x, y)| pred(px(f, x, y)))
        .count()
}

/// Like [`count_pixels`], inside the painted box without its 4px of border and padding.
fn inner_count(f: &Frame, pred: impl Fn([u8; 4]) -> bool) -> usize {
    let (x0, y0, x1, y1) = bbox(f);
    (y0 + 4..y1 - 4)
        .flat_map(|y| (x0 + 4..x1 - 4).map(move |x| (x, y)))
        .filter(|&(x, y)| pred(px(f, x, y)))
        .count()
}

fn dark(p: [u8; 4]) -> bool {
    p[0] < 100 && p[1] < 100 && p[2] < 100
}

fn blue(p: [u8; 4]) -> bool {
    p[2] > 200 && p[0] < 60
}

#[test]
fn text_input_width_follows_the_size_attribute() {
    // Border 2 + padding 2 on each side: the content width is 4 characters for `size=4` and
    // twice that for `size=8`; the default is 20 characters.
    let (w4, h4) = size("<input size=4>");
    let (w8, h8) = size("<input size=8>");
    let (w20, _) = size("<input>");
    let (w20b, _) = size("<input size=20>");
    assert_eq!(w20, w20b);
    assert_eq!((w8 - 8) as f32 / (w4 - 8) as f32, 2.0);
    assert!(((w20 - 8) as f32 / (w4 - 8) as f32 - 5.0).abs() < 0.05);
    // One line of text with padding and borders: a normal input height.
    assert_eq!(h4, h8);
    assert!((18..=26).contains(&h4), "height {h4}");
    // Unknown types act as text; zero and garbage sizes fall back to the default.
    assert_eq!(size("<input type=frobnicate>").0, w20);
    assert_eq!(size("<input size=0>").0, w20);
    assert_eq!(size("<input size=abc>").0, w20);
    // Number, password, email, search, url and tel are text fields of the same size.
    for ty in ["number", "password", "email", "search", "url", "tel"] {
        assert_eq!(size(&format!("<input type={ty}>")).0, w20, "{ty}");
    }
}

#[test]
fn textarea_size_follows_cols_and_rows() {
    let (w10, h2) = size("<textarea cols=10 rows=2></textarea>");
    let (w20, h4) = size("<textarea cols=20 rows=4></textarea>");
    assert!(w20 > w10);
    assert!(h4 > h2);
    // Content sizes are proportional (borders and padding are 8px of width, 4px + 4px of height).
    assert_eq!((w20 - 8) as f32 / (w10 - 8) as f32, 2.0);
    assert!(((h4 - 8) as f32 / (h2 - 8) as f32 - 2.0).abs() < 0.1);
    assert_eq!(
        size("<textarea></textarea>"),
        size("<textarea cols=20 rows=2></textarea>")
    );
}

#[test]
fn checkbox_and_radio_are_13_by_13() {
    for ty in ["checkbox", "radio"] {
        for extra in ["", " checked", " disabled"] {
            let (w, h) = size(&format!("<input type={ty}{extra}>"));
            assert_eq!((w, h), (13, 13), "{ty}{extra}");
        }
    }
}

#[test]
fn checked_checkbox_paints_accent_and_a_check_unchecked_does_not() {
    let (_v, on) = render("<input type=checkbox checked>", 40, 30);
    let (_v, off) = render("<input type=checkbox>", 40, 30);
    // Checked: an accent-coloured square with a white check inside it.
    let accent = count_pixels(&on, blue);
    assert!(accent > 80, "accent pixels {accent}");
    let (x0, y0, x1, y1) = bbox(&on);
    let mut whites_inside = 0;
    for y in y0 + 2..y1 - 2 {
        for x in x0 + 2..x1 - 2 {
            whites_inside += usize::from(is_white(px(&on, x, y)));
        }
    }
    assert!(whites_inside > 6, "the check mark is white on the accent");
    assert_eq!(count_pixels(&off, blue), 0);
    // Unchecked: grey outline, white face.
    let (x0, y0, x1, y1) = bbox(&off);
    assert_eq!(px(&off, (x0 + x1) / 2, (y0 + y1) / 2), [255, 255, 255, 255]);
    let edge = px(&off, x0 + 6, y0);
    assert!(edge[0] > 100 && edge[0] < 140, "outline is grey: {edge:?}");
}

#[test]
fn radio_checked_has_a_dot() {
    let (_v, on) = render("<input type=radio checked>", 40, 30);
    let (_v, off) = render("<input type=radio>", 40, 30);
    let (x0, y0, x1, y1) = bbox(&on);
    let centre = px(&on, (x0 + x1) / 2, (y0 + y1) / 2);
    assert!(blue(centre), "the dot is accent coloured: {centre:?}");
    let (x0, y0, x1, y1) = bbox(&off);
    assert!(is_white(px(&off, (x0 + x1) / 2, (y0 + y1) / 2)));
    // The corners of the box stay unpainted: it is a circle.
    assert!(is_white(px(&off, x0, y0)));
}

#[test]
fn disabled_controls_are_greyed() {
    let (_v, enabled) = render("<input type=checkbox checked>", 40, 30);
    let (_v, disabled) = render("<input type=checkbox checked disabled>", 40, 30);
    assert!(count_pixels(&enabled, blue) > 0);
    assert_eq!(count_pixels(&disabled, blue), 0);
    // A disabled text field has a grey face and grey text.
    let (_v, f) = render("<input value='abc' disabled>", 200, 40);
    let (x0, y0, _, y1) = bbox(&f);
    let inside = px(&f, x0 + 120, (y0 + y1) / 2);
    assert_eq!(inside, [235, 235, 235, 255]);
    assert_eq!(
        inner_count(&f, |p| p[0] < 60),
        0,
        "no black text on a disabled field"
    );
    let (_v, g) = render("<input value='abc'>", 200, 40);
    assert!(inner_count(&g, |p| p[0] < 60) > 5, "enabled text is black");
    let (x0, y0, _, y1) = bbox(&g);
    assert_eq!(px(&g, x0 + 120, (y0 + y1) / 2), [255, 255, 255, 255]);
}

#[test]
fn value_is_painted_and_placeholder_is_grey() {
    let (_v, with_value) = render("<input value='Hello' placeholder='Name'>", 200, 40);
    let (_v, placeholder) = render("<input placeholder='Name'>", 200, 40);
    let (_v, empty) = render("<input>", 200, 40);
    assert!(count_pixels(&with_value, dark) > 10);
    // The placeholder is grey (117), not black.
    assert_eq!(count_pixels(&placeholder, dark), 0);
    let grey = |p: [u8; 4]| (100..180).contains(&p[0]) && p[0] == p[1] && p[1] == p[2];
    assert!(count_pixels(&placeholder, grey) > count_pixels(&empty, grey) + 5);
    assert_ne!(with_value.rgba, empty.rgba);
    assert_ne!(placeholder.rgba, empty.rgba);
    // A password shows the same number of bullets whatever the characters.
    let (_v, a) = render("<input type=password value='abcd'>", 200, 40);
    let (_v, b) = render("<input type=password value='wxyz'>", 200, 40);
    assert_eq!(a.rgba, b.rgba);
    let (_v, c) = render("<input type=password value='abcdef'>", 200, 40);
    assert_ne!(a.rgba, c.rgba);
}

#[test]
fn text_is_clipped_to_the_content_box() {
    let long = "W".repeat(500);
    let (_v, f) = render(&format!("<input size=5 value='{long}'>"), 400, 40);
    let (x0, _, x1, _) = bbox(&f);
    let (w5, _) = size("<input size=5>");
    assert_eq!(x1 - x0, w5, "nothing paints outside the border box");
}

#[test]
fn buttons_size_to_their_label() {
    let (w_short, h) = size("<button>Hi</button>");
    let (w_long, h2) = size("<button>Hi there, friend</button>");
    assert!(w_long > w_short + 40);
    assert_eq!(h, h2);
    // `input type=submit` shows "Submit" unless it has a value; reset shows "Reset".
    let (ws, _) = size("<input type=submit>");
    let (ws2, _) = size("<input type=submit value='Submit'>");
    assert_eq!(ws, ws2);
    assert_ne!(
        size("<input type=reset>").0,
        size("<input type=reset value='x'>").0
    );
    assert!(
        size("<input type=button value='a much longer label'>").0
            > size("<input type=button value='a'>").0
    );
    // The label is painted dark on the grey face.
    let (_v, f) = render("<button>Click me</button>", 200, 40);
    assert!(count_pixels(&f, dark) > 20);
    let (x0, y0, _, _) = bbox(&f);
    let face = px(&f, x0 + 3, y0 + 3);
    assert_eq!(face, [239, 239, 239, 255]);
}

#[test]
fn select_shows_the_selected_option() {
    // Closed state: only the selected option's label; the options themselves paint nothing.
    let (_v, picked) = render("<select><option>One<option selected>Two</select>", 200, 40);
    let (_v, only) = render("<select><option>Two</select>", 200, 40);
    assert_eq!(picked.rgba, only.rgba);
    let (_v, first) = render("<select><option>One<option>Two</select>", 200, 40);
    let (_v, only_first) = render("<select><option>One</select>", 200, 40);
    assert_eq!(first.rgba, only_first.rgba);
    assert_ne!(first.rgba, picked.rgba);
    // The last `selected` wins; an optgroup's options count.
    let (_v, last) = render(
        "<select><option selected>One<optgroup label=g><option>Two<option selected>Three</select>",
        200,
        40,
    );
    let (_v, three) = render("<select><option>Three</select>", 200, 40);
    assert_eq!(last.rgba, three.rgba);
    // Text and arrow are painted.
    assert!(count_pixels(&picked, dark) > 10);
    // An empty select is still a box.
    let (w, h) = size("<select></select>");
    assert!(w > 20 && h > 10);
}

#[test]
fn hidden_inputs_and_unknown_content_paint_nothing_and_hit_test_reports_controls() {
    let (_v, f) = render("<input type=hidden value=x><input type=HIDDEN>", 100, 40);
    assert!(f.rgba.chunks(4).all(|p| is_white([p[0], p[1], p[2], p[3]])));
    let (v, _f) = render(
        "<input id=a type=checkbox><button id=b>go</button>",
        200,
        40,
    );
    let hit = v.hit_test(9.0, 9.0).expect("a hit");
    assert_eq!((hit.tag.as_str(), hit.id.as_deref()), ("input", Some("a")));
    let hit = v.hit_test(35.0, 10.0).expect("a hit");
    assert_eq!(hit.id.as_deref(), Some("b"));
}

#[test]
fn hostile_markup_stays_bounded() {
    let mut body = String::from("<select>");
    for i in 0..5000 {
        body.push_str(&format!("<option>{i}"));
    }
    body.push_str("</select><form>");
    for _ in 0..3000 {
        body.push_str("<input type=radio name=g>");
    }
    body.push_str("</form>");
    let (_v, f) = render(&body, 300, 200);
    assert_eq!(f.width, 300);
    let huge = "x".repeat(300_000);
    let (_v, f) = render(
        &format!(
            "<input value='{huge}' size=999999999><textarea rows=99999999 cols=99999999>{huge}</textarea>"
        ),
        300,
        200,
    );
    assert_eq!(f.height, 200);
}

#[test]
fn selectors_style_controls_from_their_attributes() {
    let (_v, f) = render(
        "<style>input{display:block;width:20px;height:20px;border:0;padding:4px;background:#00f;margin:0}\
         input:checked{background:#f00}input:disabled{background:#0f0}</style>\
         <input type=checkbox checked><input type=checkbox disabled><input type=checkbox>",
        60,
        120,
    );
    // The mark is drawn in the content box: the padding shows the box's own background (the
    // boxes are 28px high with the content-box sizing of the rule above).
    assert_eq!(px(&f, 1, 1), [255, 0, 0, 255]);
    assert_eq!(px(&f, 1, 29), [0, 255, 0, 255]);
    assert_eq!(px(&f, 1, 57), [0, 0, 255, 255]);
}
