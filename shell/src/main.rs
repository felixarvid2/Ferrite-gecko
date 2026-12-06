//! Lodestone test host: renders a page to a PNG or shows it in a window.
//!
//! This is a local test tool, not a browser. It enables `file:` URLs
//! (`EngineConfig::allow_file_urls`) because loading local fixtures is its whole
//! purpose; an embedder that loads untrusted content must not do that.

mod bench;
mod cli;
mod timings;
mod window;

use std::process::ExitCode;

use lodestone::{AllowAll, Engine, EngineConfig, LoadMode, View, ViewConfig, ViewEvent};

use cli::{Command, Options};

/// Maximum height of a `--full-page` render, in device pixels.
const MAX_FULL_PAGE_HEIGHT: u32 = 16384;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match cli::parse(&args) {
        Ok(Command::Run(options)) => options,
        Ok(Command::Help) => {
            print!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("lode-shell {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("lode-shell: {message}\nTry 'lode-shell --help'.");
            return ExitCode::FAILURE;
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("lode-shell: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: &Options) -> Result<(), String> {
    if let Some(elements) = options.bench {
        let report = bench::run(
            elements,
            options.bench_iterations,
            options.width,
            options.height,
        )?;
        print!("{report}");
        return Ok(());
    }
    if let Some(bytes) = options.timings {
        let html = if options.target.is_empty() {
            timings::generate(bytes)
        } else {
            let url = cli::resolve_target(&options.target)?;
            let path = url
                .to_file_path()
                .map_err(|()| format!("--timings needs a file, not {url}"))?;
            std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?
        };
        let report = timings::run(
            &html,
            options.timings_iterations,
            options.width,
            options.height,
            options.resize_width,
        )?;
        print!("{report}");
        return Ok(());
    }
    let url = cli::resolve_target(&options.target)?;
    // Local test host: allow file: URLs (see module docs).
    let engine = Engine::new(EngineConfig {
        allow_file_urls: true,
        system_fonts: options.system_fonts,
        ..Default::default()
    });
    let config = ViewConfig {
        width: options.width,
        height: options.height,
        scale_factor: options.scale,
    };
    let mut view = engine.create_view(config, Box::new(AllowAll));
    // The shell drives the view the way an embedder with an event loop does: loads run in
    // `pump()` (called by `report_events`).
    view.set_load_mode(LoadMode::Deferred);
    view.load_url(url.as_str());
    report_events(&mut view, options.events)?;

    match &options.png {
        Some(out) => render_png(&mut view, options, out),
        None => window::run(view, options.events),
    }
}

/// Pumps the view (runs queued loads and rendering updates), then drains and reports events; a
/// `LoadFailed` becomes an error.
pub(crate) fn report_events(view: &mut View, print_all: bool) -> Result<(), String> {
    view.pump(std::time::Instant::now());
    let mut failure = None;
    for event in view.drain_events() {
        if print_all {
            eprintln!("event: {event:?}");
        }
        match event {
            ViewEvent::TitleChanged { title: Some(title) } if !print_all => {
                eprintln!("title: {title}");
            }
            ViewEvent::Diagnostics {
                html_errors,
                css_errors,
            } if !print_all => {
                eprintln!("diagnostics: {html_errors} HTML error(s), {css_errors} CSS error(s)");
            }
            ViewEvent::LoadFailed { url, error, .. } => {
                failure = Some(format!("failed to load {url}: {error}"));
            }
            _ => {}
        }
    }
    failure.map_or(Ok(()), Err)
}

fn render_png(view: &mut View, options: &Options, out: &std::path::Path) -> Result<(), String> {
    if options.full_page {
        let scale = view.viewport().scale_factor;
        let device_height = (view.document_height() * scale).ceil() as u32;
        let height = device_height.clamp(options.height, MAX_FULL_PAGE_HEIGHT.max(options.height));
        view.resize(ViewConfig {
            width: options.width,
            height,
            scale_factor: scale,
        });
        view.drain_events();
    }
    let png = view.render().to_png();
    std::fs::write(out, png).map_err(|e| format!("cannot write {}: {e}", out.display()))
}
