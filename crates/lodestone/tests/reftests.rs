//! Regression reftests: render `tests/reftests/*.html` and compare with the
//! reviewed `*.png` references. See `tests/reftests/README.md`.

use std::path::{Path, PathBuf};

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig, ViewEvent};

const TOLERANCE: u8 = 2;
const MAX_DIFF_FRACTION: f64 = 0.001;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/reftests")
}

fn render(path: &Path) -> Frame {
    let engine = Engine::new(EngineConfig {
        allow_file_urls: true,
        ..EngineConfig::default()
    });
    let mut view = engine.create_view(
        ViewConfig {
            width: 400,
            height: 300,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    let url = Url::from_file_path(path.canonicalize().unwrap()).unwrap();
    view.load_url(url.as_str());
    let events = view.drain_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. })),
        "{}: load failed: {events:?}",
        path.display()
    );
    view.render()
}

fn write_png(path: &Path, frame: &Frame) {
    std::fs::write(path, frame.to_png()).unwrap();
}

fn read_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    assert_eq!(
        info.color_type,
        png::ColorType::Rgba,
        "reference must be RGBA"
    );
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    (info.width, info.height, buf)
}

#[test]
fn reftests() {
    let update = std::env::var_os("LODE_UPDATE_REFTESTS").is_some_and(|v| v == "1");
    let mut pages: Vec<PathBuf> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "html"))
        .collect();
    pages.sort();
    assert!(!pages.is_empty(), "no reftests found");

    let mut failures = Vec::new();
    for page in &pages {
        let name = page.file_stem().unwrap().to_string_lossy().into_owned();
        let reference = page.with_extension("png");
        let frame = render(page);
        if update {
            write_png(&reference, &frame);
            continue;
        }
        if !reference.exists() {
            failures.push(format!(
                "{name}: missing reference (run with LODE_UPDATE_REFTESTS=1)"
            ));
            continue;
        }
        let (w, h, expected) = read_png(&reference);
        let actual_path = page.with_extension("actual.png");
        if (w, h) != (frame.width, frame.height) {
            write_png(&actual_path, &frame);
            failures.push(format!(
                "{name}: size {}x{} but reference is {w}x{h}",
                frame.width, frame.height
            ));
            continue;
        }
        let mut differing = 0usize;
        let mut max_delta = 0u8;
        for (a, b) in frame.rgba.chunks_exact(4).zip(expected.chunks_exact(4)) {
            let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
            max_delta = max_delta.max(d);
            if d > TOLERANCE {
                differing += 1;
            }
        }
        let total = (w * h) as usize;
        if differing as f64 > total as f64 * MAX_DIFF_FRACTION {
            write_png(&actual_path, &frame);
            failures.push(format!(
                "{name}: {differing}/{total} pixels differ (max channel delta {max_delta}); wrote {}",
                actual_path.display()
            ));
        } else {
            // A passing run must not leave a stale actual image behind.
            let _ = std::fs::remove_file(&actual_path);
        }
    }
    assert!(
        failures.is_empty(),
        "reftest failures:\n{}",
        failures.join("\n")
    );
}
