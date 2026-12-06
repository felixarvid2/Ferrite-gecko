//! Stable-toolchain fuzz driver.
//!
//! `lode-fuzz <html|css|style_attr|pipeline|decode|data_url|image_decode|all> [--iterations N] [--seed S] [--max-len L]
//! [--slow-ms MS] [--artifacts DIR]`
//!
//! Runs generated and byte-mutated inputs; on a panic or a slow input it writes the input to
//! `<artifacts>/<target>/` and exits non-zero.

use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use lode_fuzz::generate;
use lode_fuzz::rng::Rng;

const CSS_SNIPPETS: &[&str] = &[
    "body { margin: 0; color: #333 } p { margin: 1em 0 } a:hover { color: red }",
    "div > p + p ~ span, .a.b#c[href^='x'] { border: 1px solid rgba(0,0,0,.5); padding: 2px 4px }",
    "@media screen { h1 { font: bold 2em serif } } /* c */ li:nth-child(2n+1) { display: list-item }",
];
const STYLE_SNIPPETS: &[&str] = &[
    "color: red; margin: 0 auto",
    "border: 1px solid #000; padding: 1em; font-weight: bold !important",
];

const DATA_URL_SNIPPETS: &[&str] = &[
    "text/plain;charset=utf-8,Hello%20World",
    ";base64,SGVsbG8=",
    "text/html ; charset = \"a\\\"b\" ;BASE64, SGVs bG8",
    ",",
    "image/png;base64,%00%zz%",
];

/// Smallest real images (base64): 1x1 PNG, GIF and lossless WebP.
const IMAGE_SEEDS: &[&str] = &[
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7",
    "UklGRhoAAABXRUJQVlA4TA0AAAAvAAAAEAcQERGIiP4HAA==",
];

struct Args {
    target: String,
    iterations: u64,
    seed: u64,
    max_len: usize,
    slow: Duration,
    artifacts: PathBuf,
    /// Files to run once each instead of generating inputs (`--replay FILE`, repeatable).
    replay: Vec<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let target = it.next().ok_or("missing target")?;
    let mut a = Args {
        target,
        iterations: 10_000,
        seed: 1,
        max_len: 20_000,
        slow: Duration::from_millis(2000),
        artifacts: PathBuf::from("fuzz/artifacts"),
        replay: Vec::new(),
    };
    while let Some(flag) = it.next() {
        let mut val = || it.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--iterations" => a.iterations = val()?.parse().map_err(|e| format!("{e}"))?,
            "--seed" => a.seed = val()?.parse().map_err(|e| format!("{e}"))?,
            "--max-len" => a.max_len = val()?.parse().map_err(|e| format!("{e}"))?,
            "--slow-ms" => {
                a.slow = Duration::from_millis(val()?.parse().map_err(|e| format!("{e}"))?)
            }
            "--artifacts" => a.artifacts = PathBuf::from(val()?),
            "--replay" => a.replay.push(PathBuf::from(val()?)),
            other => return Err(format!("unknown flag {other}")),
        }
    }
    Ok(a)
}

fn read_dir_files(dir: &Path, ext: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        let mut paths: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.extension().is_some_and(|e| e == ext)
                && let Ok(b) = fs::read(&p)
            {
                out.push(b);
            }
        }
    }
    out
}

/// Seed corpus: the repository's HTML fixtures (found relative to the workspace root).
fn corpus(target: &str) -> Vec<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut htmls = read_dir_files(&root.join("tests/fixtures"), "html");
    htmls.extend(read_dir_files(&root.join("tests/reftests"), "html"));
    match target {
        "css" => {
            let mut v: Vec<Vec<u8>> = CSS_SNIPPETS.iter().map(|s| s.as_bytes().to_vec()).collect();
            // Style sheets embedded in the HTML seeds make realistic CSS seeds too.
            for h in &htmls {
                let t = String::from_utf8_lossy(h);
                if let (Some(a), Some(b)) = (t.find("<style"), t.find("</style>"))
                    && let Some(gt) = t[a..].find('>')
                    && a + gt < b
                {
                    v.push(t[a + gt + 1..b].as_bytes().to_vec());
                }
            }
            v
        }
        "data_url" => DATA_URL_SNIPPETS
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect(),
        "image_decode" => IMAGE_SEEDS
            .iter()
            .filter_map(|s| lode_net::data_url::forgiving_base64_decode(s.as_bytes(), 1 << 16).ok())
            .collect(),
        "style_attr" => STYLE_SNIPPETS
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect(),
        "pipeline" => htmls
            .into_iter()
            .map(|h| {
                let mut v = vec![1, 0, 0, 0, 0, 0];
                v.extend(h);
                v
            })
            .collect(),
        _ => htmls,
    }
}

fn generated(target: &str, rng: &mut Rng, max_len: usize) -> Vec<u8> {
    match target {
        "css" => generate::css(rng, max_len),
        "style_attr" => generate::declarations(rng, 12),
        "data_url" => {
            // Pieces that steer the processor: separators, base64 markers, escapes, quotes.
            const PIECES: [&str; 14] = [
                "text/plain",
                ";base64",
                "; base64",
                ";charset=",
                "\"",
                "\\",
                ",",
                "%",
                "%41",
                "%zz",
                "=",
                "AAAA",
                " ",
                "\u{e9}",
            ];
            let mut s = String::new();
            for _ in 0..rng.below(24) {
                s.push_str(PIECES[rng.below(PIECES.len() as u32) as usize]);
            }
            s.into_bytes()
        }
        "image_decode" => {
            // A format signature (or none) followed by random bytes: each decoder is chosen by
            // the real format sniffing and fed noise.
            const MAGIC: [&[u8]; 5] = [
                b"\x89PNG\r\n\x1a\n",
                b"GIF89a",
                b"RIFF\0\0\0\0WEBPVP8L",
                b"\xff\xd8\xff\xe0\0\x10JFIF\0",
                b"",
            ];
            let mut v = MAGIC[rng.below(MAGIC.len() as u32) as usize].to_vec();
            let n = rng.below(max_len.min(4096) as u32 + 1);
            v.extend((0..n).map(|_| rng.next_u32() as u8));
            v
        }
        "decode" => {
            // Raw bytes, optionally behind a BOM or a meta, or generated HTML.
            let mut v: Vec<u8> = match rng.below(4) {
                0 => b"\xEF\xBB\xBF".to_vec(),
                1 => b"\xFF\xFE".to_vec(),
                2 => {
                    // A meta with a label of any decoder family, so each decoder is chosen by
                    // the real prescan path and fed random bytes.
                    const LABELS: [&str; 14] = [
                        "latin1",
                        "shift_jis",
                        "euc-jp",
                        "iso-2022-jp",
                        "gbk",
                        "gb18030",
                        "big5",
                        "euc-kr",
                        "x-user-defined",
                        "iso-2022-kr",
                        "koi8-r",
                        "windows-1251",
                        "utf-16",
                        "utf-8",
                    ];
                    let label = LABELS[rng.below(LABELS.len() as u32) as usize];
                    format!("<meta charset={label} ").into_bytes()
                }
                _ => Vec::new(),
            };
            if rng.chance(50) {
                v.extend(generate::html(rng, max_len));
            } else {
                let n = rng.below(max_len.min(4096) as u32 + 1);
                v.extend((0..n).map(|_| rng.next_u32() as u8));
            }
            v
        }
        "pipeline" => {
            let mut v: Vec<u8> = (0..6).map(|_| rng.next_u32() as u8).collect();
            v.extend(generate::html(rng, max_len));
            v
        }
        _ => generate::html(rng, max_len),
    }
}

fn save(dir: &Path, target: &str, kind: &str, seed: u64, iter: u64, input: &[u8]) {
    let d = dir.join(target);
    let _ = fs::create_dir_all(&d);
    let p = d.join(format!("{kind}-seed{seed}-iter{iter}"));
    match fs::write(&p, input) {
        Ok(()) => eprintln!("  saved {} ({} bytes)", p.display(), input.len()),
        Err(e) => eprintln!("  could not save {}: {e}", p.display()),
    }
}

/// Runs saved inputs once each and reports the time per input. Returns the number of failures.
fn replay(target: &str, a: &Args) -> u32 {
    let Some(f) = lode_fuzz::target(target) else {
        eprintln!("unknown target {target}");
        return 1;
    };
    let mut failures = 0u32;
    for path in &a.replay {
        let input = match fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("could not read {}: {e}", path.display());
                failures += 1;
                continue;
            }
        };
        let t = Instant::now();
        let result = panic::catch_unwind(AssertUnwindSafe(|| f(&input)));
        let dt = t.elapsed();
        let verdict = if result.is_err() {
            failures += 1;
            "PANIC"
        } else if dt > a.slow {
            failures += 1;
            "SLOW"
        } else {
            "ok"
        };
        println!(
            "[{target}] {} ({} bytes): {dt:.2?} {verdict}",
            path.display(),
            input.len()
        );
    }
    failures
}

/// Returns the number of failures (panics or slow inputs).
fn run(target: &str, a: &Args) -> u32 {
    let Some(f) = lode_fuzz::target(target) else {
        eprintln!("unknown target {target}");
        return 1;
    };
    let seeds = corpus(target);
    let mut rng = Rng::new(a.seed);
    let mut failures = 0u32;
    let mut slowest = (Duration::ZERO, 0u64);
    let mut total = Duration::ZERO;
    let start = Instant::now();
    for i in 0..a.iterations {
        let input = if !seeds.is_empty() && rng.chance(50) {
            let s = rng.pick(&seeds).clone();
            generate::mutate(&mut rng, &s, a.max_len)
        } else {
            generated(target, &mut rng, a.max_len)
        };
        let t = Instant::now();
        let result = panic::catch_unwind(AssertUnwindSafe(|| f(&input)));
        let dt = t.elapsed();
        total += dt;
        if dt > slowest.0 {
            slowest = (dt, i);
        }
        if result.is_err() {
            eprintln!("[{target}] PANIC at iteration {i} (seed {})", a.seed);
            save(&a.artifacts, target, "crash", a.seed, i, &input);
            failures += 1;
        } else if dt > a.slow {
            eprintln!("[{target}] SLOW input at iteration {i}: {dt:?}");
            save(&a.artifacts, target, "slow", a.seed, i, &input);
            failures += 1;
        }
        if failures >= 5 {
            eprintln!("[{target}] stopping after 5 failures");
            break;
        }
    }
    println!(
        "[{target}] {} iterations in {:.1?}, mean {:.2?}, slowest {:.2?} (iteration {}), {failures} failure(s)",
        a.iterations,
        start.elapsed(),
        total / a.iterations.max(1) as u32,
        slowest.0,
        slowest.1
    );
    failures
}

fn main() -> ExitCode {
    let a = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!(
                "error: {e}\nusage: lode-fuzz <html|css|style_attr|pipeline|decode|data_url|image_decode|all> [--iterations N] [--seed S] [--max-len L] [--slow-ms MS] [--artifacts DIR] [--replay FILE]..."
            );
            return ExitCode::from(2);
        }
    };
    // Keep one line per panic instead of the default multi-line report flooding the log.
    panic::set_hook(Box::new(|info| eprintln!("  panic: {info}")));
    if !a.replay.is_empty() {
        if a.target == "all" {
            eprintln!("error: --replay needs a single target");
            return ExitCode::from(2);
        }
        return if replay(&a.target, &a) > 0 {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }
    let names: Vec<&str> = if a.target == "all" {
        lode_fuzz::TARGETS.iter().map(|(n, _)| *n).collect()
    } else {
        vec![a.target.as_str()]
    };
    let failures: u32 = names.iter().map(|n| run(n, &a)).sum();
    if failures > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
