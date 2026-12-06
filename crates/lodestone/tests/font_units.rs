//! `ch` and `ex` from the bundled fonts' metrics.

use lode_css::{GenericFamily, font_unit_ratios};
use lode_text::{Family, FontContext, FontQuery};
use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

/// `lode-css` cannot depend on `lode-text`, so it carries the ratios as constants; this keeps
/// them equal to what the text crate measures on the real faces.
#[test]
fn font_unit_ratios_match_the_bundled_fonts() {
    let ctx = FontContext::with_bundled_fonts();
    let families = [
        (GenericFamily::SansSerif, Family::SansSerif),
        (GenericFamily::Serif, Family::Serif),
        (GenericFamily::Monospace, Family::Monospace),
    ];
    for (css, text) in families {
        for weight in [100, 400, 500, 599, 600, 700, 900] {
            let face = ctx.select(&FontQuery {
                family: text,
                weight,
                italic: false,
            });
            let size = 1000.0;
            let r = font_unit_ratios(css, weight);
            let ch = ctx.zero_advance(face, size) / size;
            let ex = ctx.x_height(face, size) / size;
            assert!(
                (r.ch - ch).abs() < 0.0005,
                "{css:?} {weight}: ch {} vs {ch}",
                r.ch
            );
            assert!(
                (r.ex - ex).abs() < 0.0005,
                "{css:?} {weight}: ex {} vs {ex}",
                r.ex
            );
        }
    }
}

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 200,
            height: 60,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn is_red(f: &Frame, x: u32, y: u32) -> bool {
    let i = ((y * f.width + x) * 4) as usize;
    f.rgba[i..i + 4] == [255, 0, 0, 255]
}

/// Number of red pixels in row `y`.
fn red_width(f: &Frame, y: u32) -> u32 {
    (0..f.width).filter(|&x| is_red(f, x, y)).count() as u32
}

#[test]
fn ch_sizes_a_box_by_the_zero_advance() {
    let page = |family: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;font:20px {family}}}\
             div{{width:10ch;height:10px;background:#f00}}</style><div></div>"
        )
    };
    // 10ch = 10 * 20 * ratio: 127.2 (sans), 120.5 (mono).
    assert_eq!(red_width(&render(&page("sans-serif")), 5), 127);
    assert_eq!(red_width(&render(&page("monospace")), 5), 120);
}

#[test]
fn ex_sizes_a_box_by_the_x_height() {
    let g = render(
        "<!DOCTYPE html><style>body{margin:0;font:10px serif}\
         div{width:10px;height:10ex;background:#f00}</style><div></div>",
    );
    // 10ex = 10 * 10 * 1063/2048 = 51.9px: 51 solid rows and a partly covered one (0.5em would
    // give 50).
    let rows = (0..g.height).filter(|&y| is_red(&g, 5, y)).count();
    assert_eq!(rows, 51);
}
