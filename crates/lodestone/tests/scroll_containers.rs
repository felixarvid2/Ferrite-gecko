//! Scroll containers end to end: `overflow: auto | scroll | hidden` boxes scroll from the wheel
//! and keys with chaining, paint and hit-test their scrolled content, and fragment navigation
//! and Tab focus scroll targets into view through them.

use lodestone::{
    AllowAll, Engine, EngineConfig, Frame, InputEvent, Key, Modifiers, NodeHandle, PointerButton,
    Url, View, ViewConfig,
};

fn cfg(h: u32) -> ViewConfig {
    ViewConfig {
        width: 200,
        height: h,
        scale_factor: 1.0,
    }
}

fn view_at(html: &str, url: &str) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut v = engine.create_view(cfg(200), Box::new(AllowAll));
    v.load_html(html, Url::parse(url).unwrap());
    v.drain_events();
    v
}

fn view(html: &str) -> View {
    view_at(html, "https://example.test/")
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];

fn handle(v: &mut View, id: &str) -> NodeHandle {
    v.mutate(|e| e.element_by_id(id)).flatten().expect(id)
}

fn offset(v: &mut View, id: &str) -> Option<(f32, f32)> {
    let h = handle(v, id);
    v.scroll_offset_of(h)
}

fn wheel(v: &mut View, x: f32, y: f32, dx: f32, dy: f32) {
    v.send_input(InputEvent::WheelAt {
        x,
        y,
        delta_x: dx,
        delta_y: dy,
    });
}

fn hit(v: &View, x: f32, y: f32) -> String {
    let r = v.hit_test(x, y).expect("a hit");
    r.id.unwrap_or(r.tag)
}

fn press(v: &mut View, k: Key) {
    for pressed in [true, false] {
        v.send_input(InputEvent::Key {
            key: k,
            modifiers: Modifiers::default(),
            pressed,
        });
    }
}

/// A 100x100 scroll container (`#box`) at the top with a 50 px red and a 250 px blue block
/// (content 300 px, so it scrolls by 200), then a 500 px tail: the page is 600 px tall.
fn page(overflow: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0}}\
         #box{{width:100px;height:100px;overflow:{overflow};background:#fff}}\
         #a{{height:50px;background:#f00}}#b{{height:250px;background:#00f}}\
         #tail{{height:500px;background:#0f0}}</style>\
         <div id=box><div id=a></div><div id=b></div></div><div id=tail></div>"
    )
}

#[test]
fn wheel_over_a_scroll_container_moves_its_content_not_the_page() {
    let mut v = view(&page("auto"));
    let f = v.render();
    assert_eq!((px(&f, 10, 10), px(&f, 10, 60)), (RED, BLUE));
    wheel(&mut v, 10.0, 10.0, 0.0, 30.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 30.0)));
    assert_eq!(v.scroll_y(), 0.0);
    let f = v.render();
    // The red block now covers content 30..50, i.e. box rows 0..20.
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 10, 30), BLUE);
    assert_eq!(px(&f, 10, 99), BLUE);
    // The clip still holds: the page below the box is the green tail.
    assert_eq!(px(&f, 10, 101), [0, 255, 0, 255]);
}

#[test]
fn offsets_clamp_and_a_container_at_its_end_chains_to_the_page() {
    let mut v = view(&page("scroll"));
    wheel(&mut v, 10.0, 10.0, 0.0, 1000.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 200.0)));
    assert_eq!(v.scroll_y(), 0.0, "the container took the whole delta");
    // At its end the next wheel goes to the page.
    wheel(&mut v, 10.0, 10.0, 0.0, 25.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 200.0)));
    assert_eq!(v.scroll_y(), 25.0);
    // The other direction still belongs to the container.
    wheel(&mut v, 10.0, 10.0, 0.0, -1000.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
    assert_eq!(v.scroll_y(), 25.0);
    // At the start, up chains to the page too (the box is at -25..75 now, point inside).
    wheel(&mut v, 10.0, 10.0, 0.0, -10.0);
    assert_eq!(v.scroll_y(), 15.0);
    // Outside the box the page scrolls.
    wheel(&mut v, 150.0, 10.0, 0.0, 10.0);
    assert_eq!(v.scroll_y(), 25.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
}

#[test]
fn a_scroll_box_without_overflow_lets_the_page_scroll() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}#box{width:100px;height:100px;overflow:scroll}\
         #t{height:900px}</style><div id=box><p>short</p></div><div id=t></div>",
    );
    wheel(&mut v, 10.0, 10.0, 0.0, 40.0);
    assert_eq!(v.scroll_y(), 40.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
}

#[test]
fn hit_testing_follows_the_scrolled_content() {
    let mut v = view(&page("auto"));
    assert_eq!(hit(&v, 10.0, 10.0), "a");
    assert_eq!(hit(&v, 10.0, 60.0), "b");
    wheel(&mut v, 10.0, 10.0, 0.0, 60.0);
    // Content y 60 is now at the top: block `a` (0..50) is gone.
    assert_eq!(hit(&v, 10.0, 10.0), "b");
    assert_eq!(hit(&v, 10.0, 99.0), "b");
    wheel(&mut v, 10.0, 10.0, 0.0, -40.0);
    assert_eq!(hit(&v, 10.0, 10.0), "a");
    assert_eq!(hit(&v, 10.0, 40.0), "b");
    // Outside the clip nothing of the box is hit.
    assert_eq!(hit(&v, 10.0, 150.0), "tail");
}

#[test]
fn overflow_hidden_is_scrollable_by_script_only() {
    let mut v = view(&page("hidden"));
    wheel(&mut v, 10.0, 10.0, 0.0, 30.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
    assert_eq!(v.scroll_y(), 30.0, "the wheel went to the page");
    let h = handle(&mut v, "box");
    assert_eq!(v.set_scroll_offset_of(h, 0.0, 1e9), Some((0.0, 200.0)));
    assert_eq!(v.set_scroll_offset_of(h, f32::NAN, -5.0), Some((0.0, 0.0)));
    v.set_scroll_offset_of(h, 0.0, 60.0);
    // The page is scrolled 30, so the box shows at -30..70 and its content starts at 60.
    let f = v.render();
    assert_eq!(px(&f, 10, 10), BLUE);
    // A box without overflow clipping is no container.
    let mut v = view("<div id=x>text</div>");
    let x = handle(&mut v, "x");
    assert_eq!(v.scroll_offset_of(x), None);
    assert_eq!(v.set_scroll_offset_of(x, 0.0, 10.0), None);
}

#[test]
fn horizontal_deltas_scroll_horizontally() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}#box{width:100px;height:100px;overflow:auto}\
         #w{width:300px;height:50px;background:#00f}#t{height:900px}</style>\
         <div id=box><div id=w></div></div><div id=t></div>",
    );
    wheel(&mut v, 10.0, 10.0, 40.0, 0.0);
    assert_eq!(offset(&mut v, "box"), Some((40.0, 0.0)));
    wheel(&mut v, 10.0, 10.0, 1000.0, 0.0);
    assert_eq!(offset(&mut v, "box"), Some((200.0, 0.0)));
    // The box has no vertical overflow: the page takes the vertical part of a diagonal scroll,
    // the box the horizontal one.
    wheel(&mut v, 10.0, 10.0, -50.0, 30.0);
    assert_eq!(offset(&mut v, "box"), Some((150.0, 0.0)));
    assert_eq!(v.scroll_y(), 30.0);
}

#[test]
fn nested_containers_chain_inner_to_outer_to_page() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #o{width:100px;height:100px;overflow:auto}\
         #i{width:100px;height:100px;overflow:auto}\
         #c{height:300px;background:#00f}#d{height:200px;background:#f00}#t{height:900px}</style>\
         <div id=o><div id=i><div id=c></div></div><div id=d></div></div><div id=t></div>",
    );
    wheel(&mut v, 10.0, 10.0, 0.0, 500.0);
    assert_eq!(offset(&mut v, "i"), Some((0.0, 200.0)));
    assert_eq!(offset(&mut v, "o"), Some((0.0, 0.0)));
    wheel(&mut v, 10.0, 10.0, 0.0, 70.0);
    assert_eq!(offset(&mut v, "o"), Some((0.0, 70.0)));
    assert_eq!(v.scroll_y(), 0.0);
    wheel(&mut v, 10.0, 10.0, 0.0, 500.0);
    assert_eq!(offset(&mut v, "o"), Some((0.0, 200.0)));
    wheel(&mut v, 10.0, 10.0, 0.0, 20.0);
    assert_eq!(v.scroll_y(), 20.0);
    // The outer content is 100 (the inner box) + 200 (red): scrolled to the end it shows red.
    let f = v.render();
    assert_eq!(px(&f, 10, 10), RED);
}

#[test]
fn offsets_survive_a_resize_and_clamp_when_the_content_shrinks() {
    let mut v = view(&page("auto"));
    wheel(&mut v, 10.0, 10.0, 0.0, 120.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 120.0)));
    v.resize(cfg(300));
    assert_eq!(offset(&mut v, "box"), Some((0.0, 120.0)));
    let f = v.render();
    assert_eq!(px(&f, 10, 10), BLUE);
    // Shrink the content to 150 px: the maximum is 50.
    let b = handle(&mut v, "b");
    assert!(
        v.mutate(|e| e.set_attribute(b, "style", "height:100px"))
            .unwrap()
    );
    let f = v.render();
    assert_eq!(offset(&mut v, "box"), Some((0.0, 50.0)));
    assert_eq!(px(&f, 10, 10), BLUE);
    // A restyle that leaves the geometry alone keeps the offset.
    let a = handle(&mut v, "a");
    v.mutate(|e| e.set_attribute(a, "style", "background:#f00;height:50px"));
    v.render();
    assert_eq!(offset(&mut v, "box"), Some((0.0, 50.0)));
    // Content that no longer overflows resets it.
    v.mutate(|e| e.set_attribute(b, "style", "height:10px"));
    v.render();
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
}

#[test]
fn navigation_drops_the_offsets() {
    let mut v = view(&page("auto"));
    wheel(&mut v, 10.0, 10.0, 0.0, 120.0);
    v.load_html(
        &page("auto"),
        Url::parse("https://example.test/other").unwrap(),
    );
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
    let f = v.render();
    assert_eq!(px(&f, 10, 10), RED);
}

const FRAGMENT_PAGE: &str = "<!DOCTYPE html><style>body{margin:0}\
    #go{display:block;height:20px}\
    #box{width:100px;height:100px;overflow:auto}\
    #s1{height:150px}#t{height:20px;background:#ff0}#s2{height:200px}#tail{height:500px}\
    </style><a id=go href=\"#t\">go</a>\
    <div id=box><div id=s1></div><div id=t></div><div id=s2></div></div><div id=tail></div>";

#[test]
fn a_fragment_target_in_a_scroll_container_is_scrolled_to_its_top() {
    // A fresh load with the fragment.
    let mut v = view_at(FRAGMENT_PAGE, "https://example.test/#t");
    assert_eq!(offset(&mut v, "box"), Some((0.0, 150.0)));
    // The page scrolled the container's top (y 20) to the viewport top.
    assert_eq!(v.scroll_y(), 20.0);
    let f = v.render();
    assert_eq!(px(&f, 10, 5), YELLOW);
    // A link click inside the same document does the same.
    let mut v = view(FRAGMENT_PAGE);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
    let (x, y, button, modifiers) = (5.0, 5.0, PointerButton::Primary, Modifiers::default());
    v.send_input(InputEvent::PointerDown {
        x,
        y,
        button,
        modifiers,
    });
    v.send_input(InputEvent::PointerUp {
        x,
        y,
        button,
        modifiers,
    });
    assert_eq!(offset(&mut v, "box"), Some((0.0, 150.0)));
    assert_eq!(v.scroll_y(), 20.0);
    assert_eq!(hit(&v, 10.0, 5.0), "t");
}

#[test]
fn tab_focus_scrolls_through_the_container_with_the_least_movement() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #box{width:100px;height:100px;overflow:auto}\
         #s1{height:300px}#l{display:block;height:20px}#s2{height:200px}</style>\
         <div id=box><div id=s1></div><a id=l href=\"#x\">link</a><div id=s2></div></div>\
         <div style=\"height:900px\"></div>",
    );
    press(&mut v, Key::Tab);
    assert_eq!(v.focused_id().as_deref(), Some("l"));
    // Link at content 300..320: aligned to the bottom edge of the 100 px box.
    assert_eq!(offset(&mut v, "box"), Some((0.0, 220.0)));
    assert_eq!(v.scroll_y(), 0.0);
    assert_eq!(hit(&v, 5.0, 90.0), "l");
}

#[test]
fn scroll_keys_act_on_the_container_around_the_focused_element() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #box{width:100px;height:100px;overflow:auto}\
         #l{display:block;height:20px}#s{height:400px}</style>\
         <div id=box><a id=l href=\"#x\">link</a><div id=s></div></div>\
         <div style=\"height:900px\"></div>",
    );
    // Without focus the page scrolls.
    press(&mut v, Key::ArrowDown);
    assert_eq!(v.scroll_y(), 40.0);
    press(&mut v, Key::Home);
    assert_eq!(v.scroll_y(), 0.0);
    press(&mut v, Key::Tab);
    assert_eq!(v.focused_id().as_deref(), Some("l"));
    press(&mut v, Key::ArrowDown);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 40.0)));
    assert_eq!(v.scroll_y(), 0.0);
    press(&mut v, Key::PageDown);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 130.0)));
    press(&mut v, Key::Space);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 220.0)));
    press(&mut v, Key::End);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 320.0)));
    assert_eq!(v.scroll_y(), 0.0);
    // At the end the relative keys chain to the page.
    press(&mut v, Key::ArrowDown);
    assert_eq!(v.scroll_y(), 40.0);
    // The other direction still belongs to the container.
    press(&mut v, Key::ArrowUp);
    assert_eq!(v.scroll_y(), 40.0);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 280.0)));
    press(&mut v, Key::Home);
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
}

#[test]
fn invalid_wheel_input_is_ignored() {
    let mut v = view(&page("auto"));
    for (x, y, dx, dy) in [
        (f32::NAN, 10.0, 0.0, 10.0),
        (10.0, f32::INFINITY, 0.0, 10.0),
        (10.0, 10.0, f32::NAN, 10.0),
        (10.0, 10.0, 0.0, f32::NEG_INFINITY),
    ] {
        wheel(&mut v, x, y, dx, dy);
    }
    assert_eq!(offset(&mut v, "box"), Some((0.0, 0.0)));
    // A pointer that is not finite counts as outside the viewport and scrolls the page, like
    // any other point outside it; non-finite deltas scroll nothing.
    assert_eq!(v.scroll_y(), 20.0);
    wheel(&mut v, -5.0, 10.0, 0.0, 10.0);
    assert_eq!(v.scroll_y(), 30.0);
}
