//! `--bench`: times each pipeline stage on a generated page.

use std::fmt::Write;
use std::time::Duration;

use lodestone::{Engine, EngineConfig, PipelineTimings, ViewConfig};

/// Largest element count `--bench` accepts.
pub const MAX_ELEMENTS: usize = 1_000_000;
/// Most iterations `--bench-iterations` accepts.
pub const MAX_ITERATIONS: usize = 1000;
pub const DEFAULT_ELEMENTS: usize = 10_000;
pub const DEFAULT_ITERATIONS: usize = 5;

type Pick = fn(&PipelineTimings) -> f64;

const STYLE: &str = "\
body { font-family: sans-serif; margin: 8px; }
.card { margin: 4px; padding: 6px; border: 1px solid #888; background: #f4f4f8; }
.card .inner { padding: 4px; background: #e8f0ff; }
.card .inner p.t { margin: 2px 0; color: #223; }
.card span.k { color: #a00; font-weight: bold; }
.card b { color: #060; }
ul.list { margin: 4px 0; padding-left: 24px; }
ul.list > li { margin: 1px 0; }
ul.list li span { text-decoration: underline; }
p.t { margin: 2px 0; line-height: 1.3; }
";

/// Generates a deterministic page with exactly `elements` elements (counting
/// `html`, `head`, `style` and `body`); at least 4 are needed for the skeleton.
pub fn generate(elements: usize) -> String {
    let mut html = String::new();
    html.push_str("<!DOCTYPE html><html><head><style>");
    html.push_str(STYLE);
    html.push_str("</style></head><body>");
    let mut count = 4;
    let mut i = 0usize;
    while count < elements {
        let left = elements - count;
        match (i % 3, left) {
            (0, 5..) => {
                // div.card > div.inner > p.t > (span.k, b): 5 elements.
                let _ = write!(
                    html,
                    "<div class=card><div class=inner><p class=t>Item {i} lorem ipsum dolor sit \
                     amet <span class=k>key {i}</span> and <b>bold</b> text that wraps.</p></div></div>"
                );
                count += 5;
            }
            (1, 6..) => {
                // ul.list > li*4, one li with a span: 6 elements.
                let _ = write!(
                    html,
                    "<ul class=list><li>First {i}</li><li>Second <span>marked</span></li>\
                     <li>Third</li><li>Fourth</li></ul>"
                );
                count += 6;
            }
            _ => {
                let _ = write!(html, "<p class=t>Paragraph {i} with some text.</p>");
                count += 1;
            }
        }
        i += 1;
    }
    html.push_str("</body></html>");
    html
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

/// (min, median) in milliseconds of `pick` over the runs.
fn stats(runs: &[PipelineTimings], pick: impl Fn(&PipelineTimings) -> f64) -> (f64, f64) {
    let mut v: Vec<f64> = runs.iter().map(pick).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    (v[0], median(&v))
}

/// Runs the benchmark and returns the report text.
pub fn run(elements: usize, iterations: usize, width: u32, height: u32) -> Result<String, String> {
    if elements < 4 {
        return Err("--bench needs at least 4 elements".into());
    }
    let html = generate(elements);
    let engine = Engine::new(EngineConfig::default());
    let config = ViewConfig {
        width,
        height,
        scale_factor: 1.0,
    };
    let runs: Vec<PipelineTimings> = (0..iterations)
        .map(|_| engine.time_pipeline(&html, config))
        .collect();
    let stages: [(&str, Pick); 6] = [
        ("parse", |t| ms(t.parse)),
        ("style", |t| ms(t.style)),
        ("layout", |t| ms(t.layout)),
        ("paint", |t| ms(t.paint)),
        ("raster", |t| ms(t.raster)),
        ("total", |t| {
            ms(t.parse + t.style + t.layout + t.paint + t.raster)
        }),
    ];
    let first = &runs[0];
    let mut out = String::new();
    let _ = writeln!(out, "elements:      {elements}");
    let _ = writeln!(out, "html bytes:    {}", html.len());
    let _ = writeln!(out, "dom nodes:     {}", first.dom_nodes);
    let _ = writeln!(out, "display items: {}", first.display_items);
    let _ = writeln!(out, "viewport:      {width}x{height}");
    let _ = writeln!(out, "iterations:    {iterations}");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{:<8} {:>12} {:>12}",
        "stage", "min (ms)", "median (ms)"
    );
    for (name, pick) in stages {
        let (min, med) = stats(&runs, pick);
        let _ = writeln!(out, "{name:<8} {min:>12.2} {med:>12.2}");
    }
    let _ = writeln!(
        out,
        "\npaint = display list + culling index; raster = one viewport at scroll 0."
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_exact_element_counts() {
        for n in [4, 5, 9, 10, 11, 100, 257] {
            let html = generate(n);
            // Every element has exactly one start tag ("<" followed by a letter).
            let starts = html
                .as_bytes()
                .windows(2)
                .filter(|w| w[0] == b'<' && w[1].is_ascii_alphabetic())
                .count();
            assert_eq!(starts, n, "n = {n}");
        }
    }

    #[test]
    fn generation_is_deterministic() {
        assert_eq!(generate(500), generate(500));
    }
}
