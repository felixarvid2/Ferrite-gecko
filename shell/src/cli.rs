//! Command-line parsing (std only).

use std::path::PathBuf;

use lodestone::Url;

use crate::{bench, timings};

pub const HELP: &str = "\
Lodestone test host

Usage: lode-shell [OPTIONS] <FILE.html | URL>

Options:
  --png <OUT>     Render once, write a PNG and exit (headless)
  --width <px>    Viewport width in device pixels (default 800)
  --height <px>   Viewport height in device pixels (default 600)
  --scale <f>     Device scale factor (default 1.0)
  --full-page     With --png: use the document height (capped at 16384)
  --window        Open a window (default when --png is not given)
  --events        Print view events to stderr
  --allow-network Allow http(s) URLs (built-in HTTP client with TLS certificate
                  verification, redirects, no cookies, no cache); without it the shell
                  makes no network access and an http(s) URL is refused
  --system-fonts  Match font-family names against the system's fonts (output then
                  depends on the machine; the default uses only the bundled fonts)
  --bench [N]     Time parse/style/layout/paint/raster on a generated page of N
                  elements (default 10000, at most 1000000); needs no file
  --bench-iterations <n>
                  With --bench: runs per stage (default 5, at most 1000)
  --timings [BYTES]
                  Time each layout stage of a full layout and of a resize relayout, on
                  FILE.html if given, else on a generated text-heavy page of about BYTES
                  (default 540000, at most 67108864); --width is the first width
  --resize-width <px>
                  With --timings: the width after the resize (default 640)
  --timings-iterations <n>
                  With --timings: runs, the minimum per stage is printed (default 3, at most 100)
  -h, --help      Show this help
  --version       Show the version

Window keys: Alt+Left/Right back/forward, F5 or Ctrl+R reload, arrows,
Home/End/PageUp/PageDown scroll, Escape or Ctrl+Q quit.
";

#[derive(Debug, PartialEq)]
pub struct Options {
    pub target: String,
    pub png: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub full_page: bool,
    pub events: bool,
    /// `--system-fonts`: also use the operating system's fonts.
    pub system_fonts: bool,
    /// `--allow-network`: give the view an `HttpFetcher`.
    pub allow_network: bool,
    /// `--bench`: element count of the generated page.
    pub bench: Option<usize>,
    pub bench_iterations: usize,
    /// `--timings`: `Some(bytes)` of the generated page (used when no file is given).
    pub timings: Option<usize>,
    pub resize_width: u32,
    pub timings_iterations: usize,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Run(Options),
    Help,
    Version,
}

fn value<'a>(it: &mut impl Iterator<Item = &'a String>, flag: &str) -> Result<&'a String, String> {
    it.next().ok_or_else(|| format!("{flag} needs a value"))
}

fn number<T: std::str::FromStr>(text: &str, flag: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("invalid value for {flag}: {text}"))
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let mut target = None;
    let mut png = None;
    let (mut width, mut height, mut scale) = (800u32, 600u32, 1.0f32);
    let (mut full_page, mut events, mut window) = (false, false, false);
    let mut system_fonts = false;
    let mut allow_network = false;
    let mut bench = None;
    let mut bench_iterations = None;
    let mut timings = None;
    let mut resize_width = timings::DEFAULT_RESIZE_WIDTH;
    let mut timings_iterations = None;
    let mut it = args.iter().peekable();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--version" => return Ok(Command::Version),
            "--png" => png = Some(PathBuf::from(value(&mut it, "--png")?)),
            "--width" => width = number(value(&mut it, "--width")?, "--width")?,
            "--height" => height = number(value(&mut it, "--height")?, "--height")?,
            "--scale" => scale = number(value(&mut it, "--scale")?, "--scale")?,
            "--full-page" => full_page = true,
            "--window" => window = true,
            "--events" => events = true,
            "--system-fonts" => system_fonts = true,
            "--allow-network" => allow_network = true,
            "--bench" => {
                // The count is optional: only a purely numeric next argument is taken.
                let n = match it.next_if(|a| !a.is_empty() && a.bytes().all(|b| b.is_ascii_digit()))
                {
                    Some(text) => number(text, "--bench")?,
                    None => bench::DEFAULT_ELEMENTS,
                };
                if !(4..=bench::MAX_ELEMENTS).contains(&n) {
                    return Err(format!(
                        "--bench must be between 4 and {} elements",
                        bench::MAX_ELEMENTS
                    ));
                }
                bench = Some(n);
            }
            "--timings" => {
                let n = match it.next_if(|a| !a.is_empty() && a.bytes().all(|b| b.is_ascii_digit()))
                {
                    Some(text) => number(text, "--timings")?,
                    None => timings::DEFAULT_BYTES,
                };
                if !(1000..=timings::MAX_BYTES).contains(&n) {
                    return Err(format!(
                        "--timings must be between 1000 and {} bytes",
                        timings::MAX_BYTES
                    ));
                }
                timings = Some(n);
            }
            "--resize-width" => {
                resize_width = number(value(&mut it, "--resize-width")?, "--resize-width")?;
            }
            "--timings-iterations" => {
                let n: usize = number(
                    value(&mut it, "--timings-iterations")?,
                    "--timings-iterations",
                )?;
                if !(1..=timings::MAX_ITERATIONS).contains(&n) {
                    return Err(format!(
                        "--timings-iterations must be between 1 and {}",
                        timings::MAX_ITERATIONS
                    ));
                }
                timings_iterations = Some(n);
            }
            "--bench-iterations" => {
                let n: usize = number(value(&mut it, "--bench-iterations")?, "--bench-iterations")?;
                if !(1..=bench::MAX_ITERATIONS).contains(&n) {
                    return Err(format!(
                        "--bench-iterations must be between 1 and {}",
                        bench::MAX_ITERATIONS
                    ));
                }
                bench_iterations = Some(n);
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            positional => {
                if target.replace(positional.to_string()).is_some() {
                    return Err("only one file or URL may be given".into());
                }
            }
        }
    }
    if bench.is_some() {
        if target.is_some() || png.is_some() || window || full_page || events {
            return Err(
                "--bench cannot be combined with a file, --png, --window, --full-page or --events"
                    .into(),
            );
        }
    } else if bench_iterations.is_some() {
        return Err("--bench-iterations needs --bench".into());
    }
    if allow_network && (bench.is_some() || timings.is_some()) {
        return Err("--allow-network cannot be combined with --bench or --timings".into());
    }
    if timings.is_some() {
        if bench.is_some() || png.is_some() || window || full_page || events {
            return Err(
                "--timings cannot be combined with --bench, --png, --window, --full-page or --events"
                    .into(),
            );
        }
        if resize_width == 0 {
            return Err("--resize-width must be at least 1".into());
        }
    } else if timings_iterations.is_some() {
        return Err("--timings-iterations needs --timings".into());
    }
    let target = match (target, bench, timings) {
        (Some(t), _, _) => t,
        (None, Some(_), _) | (None, _, Some(_)) => String::new(),
        (None, None, None) => return Err("missing <FILE.html | URL>".into()),
    };
    if width == 0 || height == 0 {
        return Err("--width and --height must be at least 1".into());
    }
    if !(scale.is_finite() && scale > 0.0) {
        return Err("--scale must be a positive number".into());
    }
    if window && png.is_some() {
        return Err("--window and --png cannot be combined".into());
    }
    if full_page && png.is_none() {
        return Err("--full-page needs --png".into());
    }
    Ok(Command::Run(Options {
        target,
        png,
        width,
        height,
        scale,
        full_page,
        events,
        system_fonts,
        allow_network,
        bench,
        bench_iterations: bench_iterations.unwrap_or(bench::DEFAULT_ITERATIONS),
        timings,
        resize_width,
        timings_iterations: timings_iterations.unwrap_or(timings::DEFAULT_ITERATIONS),
    }))
}

/// Turns a bare path into an absolute `file:` URL; URLs with a scheme pass through.
pub fn resolve_target(target: &str) -> Result<Url, String> {
    // A single-letter "scheme" is a Windows drive letter, not a URL.
    if let Ok(url) = Url::parse(target)
        && url.scheme().len() > 1
    {
        return Ok(url);
    }
    let path = std::fs::canonicalize(target).map_err(|e| format!("cannot open {target}: {e}"))?;
    Url::from_file_path(&path)
        .map_err(|()| format!("cannot make a file URL from {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_png_options() {
        let c = parse(&args(&["--png", "o.png", "--width", "320", "a.html"])).unwrap();
        let Command::Run(o) = c else { panic!() };
        assert_eq!(o.width, 320);
        assert_eq!(o.height, 600);
        assert_eq!(o.png, Some(PathBuf::from("o.png")));
    }

    #[test]
    fn system_fonts_flag_is_opt_in() {
        let Command::Run(o) = parse(&args(&["a.html"])).unwrap() else {
            panic!()
        };
        assert!(!o.system_fonts);
        let Command::Run(o) = parse(&args(&["--system-fonts", "a.html"])).unwrap() else {
            panic!()
        };
        assert!(o.system_fonts);
    }

    #[test]
    fn allow_network_flag_is_opt_in() {
        let Command::Run(o) = parse(&args(&["http://a.test/"])).unwrap() else {
            panic!()
        };
        assert!(!o.allow_network);
        let Command::Run(o) = parse(&args(&["--allow-network", "http://a.test/"])).unwrap() else {
            panic!()
        };
        assert!(o.allow_network);
        assert_eq!(o.target, "http://a.test/");
        assert!(parse(&args(&["--allow-network", "--bench"])).is_err());
        assert!(parse(&args(&["--allow-network", "--timings"])).is_err());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["--bogus", "a"])).is_err());
        assert!(parse(&args(&["--width", "x", "a"])).is_err());
        assert!(parse(&args(&["--full-page", "a"])).is_err());
        assert!(parse(&args(&["a", "b"])).is_err());
    }

    #[test]
    fn parses_bench_options() {
        let run = |a: &[&str]| match parse(&args(a)).unwrap() {
            Command::Run(o) => o,
            _ => panic!(),
        };
        assert_eq!(run(&["--bench"]).bench, Some(10_000));
        assert_eq!(run(&["--bench", "250"]).bench, Some(250));
        let o = run(&["--bench", "--bench-iterations", "2", "--width", "300"]);
        assert_eq!(
            (o.bench, o.bench_iterations, o.width),
            (Some(10_000), 2, 300)
        );
        assert!(parse(&args(&["--bench", "1000001"])).is_err());
        assert!(parse(&args(&["--bench", "3"])).is_err());
        assert!(parse(&args(&["--bench-iterations", "0", "--bench"])).is_err());
        assert!(parse(&args(&["--bench-iterations", "3"])).is_err());
        assert!(parse(&args(&["--bench", "a.html"])).is_err());
    }

    #[test]
    fn parses_timings_options() {
        let run = |a: &[&str]| match parse(&args(a)).unwrap() {
            Command::Run(o) => o,
            _ => panic!(),
        };
        let o = run(&["--timings"]);
        assert_eq!(
            (o.timings, o.resize_width, o.timings_iterations),
            (Some(540_000), 640, 3)
        );
        let o = run(&["--timings", "5400000", "--resize-width", "500"]);
        assert_eq!((o.timings, o.resize_width), (Some(5_400_000), 500));
        assert_eq!(run(&["--timings", "a.html"]).target, "a.html");
        assert!(parse(&args(&["--timings", "999"])).is_err());
        assert!(parse(&args(&["--timings", "--resize-width", "0"])).is_err());
        assert!(parse(&args(&["--timings-iterations", "2"])).is_err());
        assert!(parse(&args(&["--timings", "--bench"])).is_err());
        assert!(parse(&args(&["--timings", "--png", "o.png"])).is_err());
    }

    #[test]
    fn urls_pass_through() {
        assert_eq!(
            resolve_target("about:blank").unwrap().as_str(),
            "about:blank"
        );
        assert!(resolve_target("/definitely/not/here.html").is_err());
    }
}
