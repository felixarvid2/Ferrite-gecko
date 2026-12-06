//! End-to-end tests of the `lode-shell` binary.

use std::path::PathBuf;
use std::process::{Command, Output};

fn shell(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lode-shell"))
        .args(args)
        .output()
        .expect("run lode-shell")
}

fn fixture() -> String {
    format!(
        "{}/../tests/fixtures/hello.html",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn temp_png(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lode-shell-{}-{name}.png", std::process::id()))
}

/// (width, height) from a PNG's signature and IHDR chunk.
fn png_size(bytes: &[u8]) -> (u32, u32) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    assert_eq!(&bytes[12..16], b"IHDR");
    let be = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
    (be(16), be(20))
}

#[test]
fn help_exits_zero() {
    let out = shell(&["--help"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("--png"));
}

#[test]
fn bad_args_exit_one() {
    let out = shell(&["--bogus"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn missing_file_exits_one() {
    let out = shell(&[
        "--png",
        temp_png("missing").to_str().unwrap(),
        "/no/such/file.html",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot open"));
}

#[test]
fn renders_png() {
    let path = temp_png("render");
    let out = shell(&["--png", path.to_str().unwrap(), &fixture()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(png_size(&bytes), (800, 600));
}

#[test]
fn full_page_is_at_least_viewport_height() {
    let path = temp_png("full");
    let out = shell(&["--png", path.to_str().unwrap(), "--full-page", &fixture()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let (w, h) = png_size(&bytes);
    assert_eq!(w, 800);
    assert!(h >= 600);
}

#[test]
fn bench_prints_stage_table() {
    let out = shell(&["--bench", "200", "--bench-iterations", "1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    for needle in [
        "elements:      200",
        "dom nodes:",
        "display items:",
        "stage",
        "min (ms)",
        "median (ms)",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
    }
    for stage in ["parse", "style", "layout", "paint", "raster", "total"] {
        let row = text
            .lines()
            .find(|l| l.starts_with(stage))
            .unwrap_or_else(|| panic!("no {stage} row in:\n{text}"));
        let cells: Vec<&str> = row.split_whitespace().collect();
        assert_eq!(cells.len(), 3, "{row}");
        assert!(cells[1].parse::<f64>().is_ok() && cells[2].parse::<f64>().is_ok());
    }
}

#[test]
fn bench_rejects_oversized_count() {
    let out = shell(&["--bench", "1000001"]);
    assert_eq!(out.status.code(), Some(1));
}

// ---- --allow-network (local sockets only) ----

use std::io::{Read, Write};
use std::net::TcpListener;

/// Serves `connections` requests on a local port: `/old` redirects to `/new`, `/new` is an HTML
/// page, `/plain` is `text/plain`. Returns the port and a handle that yields the request paths.
fn serve(connections: usize) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let mut paths = Vec::new();
        for _ in 0..connections {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, headers, body) = match path.as_str() {
                "/old" => ("302 Found", "Location: /new\r\n", ""),
                "/new" => (
                    "200 OK",
                    "Content-Type: text/html\r\n",
                    "<!DOCTYPE html><title>Over HTTP</title><p>hello</p>",
                ),
                "/plain" => (
                    "200 OK",
                    "Content-Type: text/plain\r\n",
                    "<b>not markup</b>",
                ),
                _ => (
                    "404 Not Found",
                    "Content-Type: text/html\r\n",
                    "<title>Gone</title>",
                ),
            };
            let response = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            paths.push(path);
        }
        paths
    });
    (port, handle)
}

#[test]
fn http_is_refused_without_allow_network() {
    // The shell must not even try to connect, and it must say why.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let path = temp_png("nonet");
    let url = format!("http://127.0.0.1:{port}/new");
    let out = shell(&["--png", path.to_str().unwrap(), &url]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--allow-network"), "{err}");
    assert!(!path.exists());
    assert!(listener.accept().is_err(), "the shell connected anyway");
}

#[test]
fn allow_network_loads_an_http_page_through_a_redirect() {
    let (port, server) = serve(2);
    let path = temp_png("net");
    let out = shell(&[
        "--allow-network",
        "--events",
        "--png",
        path.to_str().unwrap(),
        &format!("http://127.0.0.1:{port}/old"),
    ]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert_eq!(server.join().unwrap(), ["/old", "/new"]);
    // The page URL is the final URL, and its title arrived.
    let committed = err
        .lines()
        .find(|l| l.contains("UrlChanged"))
        .unwrap_or_default();
    assert!(
        committed.contains("path: \"/new\"") && committed.contains(&port.to_string()),
        "{err}"
    );
    assert!(err.contains("Over HTTP"), "{err}");
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(png_size(&bytes), (800, 600));
}

#[test]
fn allow_network_renders_text_plain() {
    let (port, server) = serve(1);
    let path = temp_png("plain");
    let out = shell(&[
        "--allow-network",
        "--png",
        path.to_str().unwrap(),
        &format!("http://127.0.0.1:{port}/plain"),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    server.join().unwrap();
    let _ = std::fs::remove_file(&path);
}

#[test]
fn allow_network_reports_a_refused_connection() {
    // Bind and drop to get a port nothing listens on.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let path = temp_png("refused");
    let out = shell(&[
        "--allow-network",
        "--png",
        path.to_str().unwrap(),
        &format!("http://127.0.0.1:{port}/"),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("failed to load"));
}
