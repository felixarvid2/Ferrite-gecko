//! Command-line parsing (std only).

use std::path::PathBuf;

use gecko::Url;

pub const HELP: &str = "\
Ferrite Gecko test host

Usage: gecko-shell [OPTIONS] <FILE.html | URL>

Options:
  --png <OUT>     Render once, write a PNG and exit (headless)
  --width <px>    Viewport width in device pixels (default 800)
  --height <px>   Viewport height in device pixels (default 600)
  --scale <f>     Device scale factor (default 1.0)
  --full-page     With --png: use the document height (capped at 16384)
  --window        Open a window (default when --png is not given)
  --events        Print view events to stderr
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
    let mut it = args.iter();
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
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            positional => {
                if target.replace(positional.to_string()).is_some() {
                    return Err("only one file or URL may be given".into());
                }
            }
        }
    }
    let target = target.ok_or("missing <FILE.html | URL>")?;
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
    fn rejects_bad_input() {
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["--bogus", "a"])).is_err());
        assert!(parse(&args(&["--width", "x", "a"])).is_err());
        assert!(parse(&args(&["--full-page", "a"])).is_err());
        assert!(parse(&args(&["a", "b"])).is_err());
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
