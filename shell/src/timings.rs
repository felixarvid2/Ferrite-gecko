//! `--timings`: per-stage times of a full layout and of a resize relayout.
//!
//! The input is a file or a generated, deterministic, text-heavy page of about a given size
//! (paragraphs with inline elements, lists, headings, quotes and a few tables). The stages come
//! from [`lodestone::Engine::time_resize`].

use std::fmt::Write;
use std::time::Duration;

use lodestone::{Engine, EngineConfig, PassTimings, ResizeTimings, ViewConfig};

/// Largest generated page `--timings` accepts, in bytes.
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
pub const DEFAULT_BYTES: usize = 540_000;
pub const DEFAULT_ITERATIONS: usize = 3;
pub const MAX_ITERATIONS: usize = 100;
pub const DEFAULT_RESIZE_WIDTH: u32 = 640;

const STYLE: &str = "\
body { font-family: serif; margin: 12px; line-height: 1.4; }
h2 { margin: 14px 0 6px; font-size: 20px; }
p { margin: 6px 0; text-align: justify; }
em { font-style: italic; } strong { font-weight: bold; }
a { color: #05c; text-decoration: underline; }
code { font-family: monospace; background: #eee; }
ul, ol { margin: 6px 0; padding-left: 28px; }
blockquote { margin: 8px 24px; padding-left: 8px; border-left: 3px solid #999; color: #333; }
table { border-collapse: separate; border-spacing: 2px; margin: 8px 0; }
td, th { border: 1px solid #aaa; padding: 3px 6px; }
";

const WORDS: &[&str] = &[
    "the",
    "of",
    "and",
    "a",
    "to",
    "in",
    "is",
    "that",
    "for",
    "it",
    "as",
    "was",
    "with",
    "be",
    "by",
    "on",
    "not",
    "he",
    "this",
    "are",
    "or",
    "his",
    "from",
    "at",
    "which",
    "but",
    "have",
    "an",
    "had",
    "they",
    "you",
    "were",
    "their",
    "one",
    "all",
    "we",
    "can",
    "her",
    "has",
    "there",
    "been",
    "if",
    "more",
    "when",
    "will",
    "would",
    "who",
    "so",
    "no",
    "browser",
    "engine",
    "layout",
    "paragraph",
    "rendering",
    "document",
    "width",
    "viewport",
    "inline",
    "stylesheet",
    "typography",
    "character",
    "fragmentation",
    "extraordinarily",
    "internationalisation",
    "responsibilities",
    "approximately",
    "notwithstanding",
    "implementation",
];

/// A small deterministic generator (xorshift64*), so the page is the same on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n.max(1)
    }
}

/// `lo + below(span)` words.
fn words(rng: &mut Rng, out: &mut String, lo: usize, span: usize) {
    let count = lo + rng.below(span);
    for i in 0..count {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(WORDS[rng.below(WORDS.len())]);
    }
}

fn inline_element(rng: &mut Rng, out: &mut String, tag: &str, attrs: &str, max_words: usize) {
    let _ = write!(out, " <{tag}{attrs}>");
    words(rng, out, 1, max_words);
    let _ = write!(out, "</{tag}> ");
}

fn paragraph(rng: &mut Rng, out: &mut String) {
    out.push_str("<p>");
    for _ in 0..2 + rng.below(4) {
        words(rng, out, 6, 30);
        match rng.below(5) {
            0 => inline_element(rng, out, "em", "", 4),
            1 => inline_element(rng, out, "strong", "", 3),
            2 => inline_element(rng, out, "a", " href=\"#x\"", 3),
            3 => inline_element(rng, out, "code", "", 2),
            _ => out.push_str(". "),
        }
    }
    words(rng, out, 4, 12);
    out.push_str(".</p>\n");
}

fn list(rng: &mut Rng, out: &mut String) {
    let tag = if rng.below(2) == 0 { "ul" } else { "ol" };
    let _ = write!(out, "<{tag}>");
    for _ in 0..3 + rng.below(6) {
        out.push_str("<li>");
        words(rng, out, 3, 16);
        if rng.below(3) == 0 {
            inline_element(rng, out, "em", "", 2);
        }
        out.push_str("</li>");
    }
    let _ = writeln!(out, "</{tag}>");
}

fn table(rng: &mut Rng, out: &mut String) {
    out.push_str("<table>");
    for r in 0..4 + rng.below(4) {
        out.push_str("<tr>");
        for _ in 0..3 + rng.below(2) {
            let tag = if r == 0 { "th" } else { "td" };
            let _ = write!(out, "<{tag}>");
            words(rng, out, 1, 8);
            let _ = write!(out, "</{tag}>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>\n");
}

/// Generates a deterministic text-heavy page of at least `bytes` bytes (a few KB over at most).
/// A heading comes every 40 blocks, lists, a quote and a table (about 1 block in 40) in between.
pub fn generate(bytes: usize) -> String {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut html = String::with_capacity(bytes + 4096);
    let _ = writeln!(
        html,
        "<!DOCTYPE html><html><head><title>t</title><style>{STYLE}</style></head><body>"
    );
    let mut block = 0usize;
    while html.len() < bytes {
        match block % 40 {
            0 => {
                html.push_str("<h2>");
                words(&mut rng, &mut html, 3, 5);
                html.push_str("</h2>\n");
            }
            7 | 23 => list(&mut rng, &mut html),
            15 => {
                html.push_str("<blockquote>");
                words(&mut rng, &mut html, 20, 40);
                html.push_str("</blockquote>\n");
            }
            31 => table(&mut rng, &mut html),
            _ => paragraph(&mut rng, &mut html),
        }
        block += 1;
    }
    html.push_str("</body></html>");
    html
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

type Pick = fn(&PassTimings) -> Duration;

/// Per-field minimum over the runs (the least disturbed measurement of each stage).
fn min_pass(runs: &[ResizeTimings], pick: impl Fn(&ResizeTimings) -> &PassTimings) -> PassTimings {
    let mut best = *pick(&runs[0]);
    for r in &runs[1..] {
        let p = pick(r);
        best.style = best.style.min(p.style);
        best.paint = best.paint.min(p.paint);
        let (b, l) = (&mut best.layout, &p.layout);
        b.box_gen = b.box_gen.min(l.box_gen);
        b.whitespace = b.whitespace.min(l.whitespace);
        b.shaping = b.shaping.min(l.shaping);
        b.line_breaking = b.line_breaking.min(l.line_breaking);
        b.layout = b.layout.min(l.layout);
        b.total = b.total.min(l.total);
    }
    best
}

/// Runs the measurement on `html` and returns the report text.
pub fn run(
    html: &str,
    iterations: usize,
    width: u32,
    height: u32,
    resized_width: u32,
) -> Result<String, String> {
    if resized_width == 0 {
        return Err("--resize-width must be at least 1".into());
    }
    let engine = Engine::new(EngineConfig::default());
    let config = ViewConfig {
        width,
        height,
        scale_factor: 1.0,
    };
    let runs: Vec<ResizeTimings> = (0..iterations.max(1))
        .map(|_| engine.time_resize(html, config, resized_width))
        .collect();
    let parse = runs.iter().map(|r| r.parse).min().unwrap_or_default();
    let full = min_pass(&runs, |r| &r.full);
    let resize = min_pass(&runs, |r| &r.resize);
    let mut out = String::new();
    let _ = writeln!(out, "html bytes:    {}", html.len());
    let _ = writeln!(out, "dom nodes:     {}", runs[0].dom_nodes);
    let _ = writeln!(out, "display items: {}", runs[0].display_items);
    let _ = writeln!(
        out,
        "layout cache:  {} entries, {:.1} MiB{}",
        runs[0].cache_entries,
        runs[0].cache_bytes as f64 / (1024.0 * 1024.0),
        if runs[0].cache_full {
            " (cap reached)"
        } else {
            ""
        }
    );
    let _ = writeln!(out, "iterations:    {} (minimum per stage)", runs.len());
    let _ = writeln!(out, "parse:         {:.1} ms", ms(parse));
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{:<26} {:>12} {:>12}",
        "stage (ms)",
        format!("full {width}"),
        format!("resize {resized_width}")
    );
    let rows: [(&str, Pick); 9] = [
        ("cascade (style)", |p| p.style),
        ("box generation", |p| p.layout.box_gen),
        ("whitespace processing", |p| p.layout.whitespace),
        ("shaping", |p| p.layout.shaping),
        ("line break opportunities", |p| p.layout.line_breaking),
        ("block/inline/flex/grid", |p| p.layout.layout),
        ("layout total", |p| p.layout.total),
        ("display list + index", |p| p.paint),
        ("style+layout+display list", |p| p.total()),
    ];
    for (name, pick) in rows {
        let _ = writeln!(
            out,
            "{name:<26} {:>12.1} {:>12.1}",
            ms(pick(&full)),
            ms(pick(&resize))
        );
    }
    let _ = writeln!(
        out,
        "\nA resize recomputes styles, lays out again and rebuilds the display list (View::resize).\n\
         \"block/inline/flex/grid\" is layout minus the four timed stages (line filling, boxes,\n\
         tables, intrinsic sizing, without their shaping, whitespace and break computation)."
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_is_deterministic_and_sized() {
        assert_eq!(generate(20_000), generate(20_000));
        let page = generate(200_000);
        assert!(page.len() >= 200_000 && page.len() < 210_000);
        for tag in ["<table>", "<h2>", "<blockquote>", "<em>", "<a href"] {
            assert!(page.contains(tag), "{tag}");
        }
        assert!(page.contains("<ul>") || page.contains("<ol>"));
    }

    #[test]
    fn reports_every_stage() {
        let report = run(&generate(20_000), 1, 400, 300, 300).unwrap();
        for stage in [
            "shaping",
            "whitespace processing",
            "box generation",
            "resize 300",
        ] {
            assert!(report.contains(stage), "{report}");
        }
        assert!(run("<p>x", 1, 400, 300, 0).is_err());
    }
}
