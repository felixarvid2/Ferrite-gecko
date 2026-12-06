//! End to end: `overflow-clip-margin` grows the `overflow: clip` clip outward from a chosen box.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 200,
            height: 200,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// A 50x50 container at (50, 50) holding a red 60x60 child: it sticks out by 10px on the right
/// and bottom.
fn margin_page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #c{{position:relative;left:50px;top:50px;width:50px;height:50px;{style}}}\
         #k{{width:60px;height:60px;background:red}}</style><div id=c><div id=k></div></div>"
    )
}

#[test]
fn margin_extends_the_clip() {
    assert_eq!(px(&render(&margin_page("overflow:clip")), 105, 105), WHITE);
    let f = render(&margin_page("overflow:clip;overflow-clip-margin:10px"));
    assert_eq!(px(&f, 105, 105), RED);
    assert_eq!(px(&f, 109, 75), RED);
    let f = render(&margin_page("overflow:clip;overflow-clip-margin:4px"));
    assert_eq!(px(&f, 102, 75), RED);
    assert_eq!(px(&f, 106, 75), WHITE);
    // One axis only: the other axis is visible.
    let f = render(&margin_page("overflow-x:clip;overflow-clip-margin:4px"));
    assert_eq!(px(&f, 102, 75), RED);
    assert_eq!(px(&f, 106, 75), WHITE);
    assert_eq!(px(&f, 75, 108), RED);
}

#[test]
fn visual_boxes() {
    let tail = "box-sizing:border-box;padding:10px;border:5px solid #00f;";
    let page = |m: &str| margin_page(&format!("{tail}overflow:clip;{m}"));
    // Border box 50..100, padding box 55..95, content box 65..85.
    let f = render(&page("overflow-clip-margin:content-box"));
    assert_eq!(
        px(&f, 90, 75),
        WHITE,
        "content-box clips inside the padding"
    );
    assert_eq!(px(&f, 75, 75), RED);
    let f = render(&page("overflow-clip-margin:padding-box"));
    assert_eq!(px(&f, 90, 75), RED);
    assert_eq!(px(&f, 97, 75), [0, 0, 255, 255], "the border shows");
    assert_eq!(px(&f, 102, 75), WHITE);
    let f = render(&page("overflow-clip-margin:border-box 5px"));
    assert_eq!(px(&f, 97, 75), RED);
    assert_eq!(px(&f, 104, 75), RED);
    assert_eq!(px(&f, 106, 75), WHITE);
}

#[test]
fn ignored_unless_clip() {
    for o in ["hidden", "scroll", "auto"] {
        let f = render(&margin_page(&format!(
            "overflow:{o};overflow-clip-margin:10px"
        )));
        assert_eq!(px(&f, 105, 105), WHITE, "{o}");
    }
}

#[test]
fn grows_the_rounded_corner() {
    // Box 50..100 with a 20px radius; a 10px margin makes the clip 40..110 with radius 30.
    let page = |m: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             #c{{position:absolute;left:50px;top:50px;width:50px;height:50px;\
             border-radius:20px;overflow:clip;{m}}}\
             #k{{position:absolute;left:-10px;top:-10px;width:70px;height:70px;background:red}}\
             </style><div id=c><div id=k></div></div>"
        )
    };
    let plain = render(&page(""));
    let grown = render(&page("overflow-clip-margin:10px"));
    assert_eq!(px(&plain, 75, 75), RED);
    assert_eq!(px(&grown, 75, 75), RED);
    assert_eq!(px(&plain, 45, 75), WHITE);
    assert_eq!(px(&grown, 45, 75), RED);
    // (50, 50) is within 30 of the corner centre (70, 70) but not within 20.
    assert_eq!(px(&plain, 52, 52), WHITE);
    assert_eq!(px(&grown, 50, 50), RED);
    // (42, 42) is outside the grown radius.
    assert_eq!(px(&grown, 42, 42), WHITE);
}
