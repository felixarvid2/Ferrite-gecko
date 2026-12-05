//! End-to-end tests of the `gecko-shell` binary.

use std::path::PathBuf;
use std::process::{Command, Output};

fn shell(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gecko-shell"))
        .args(args)
        .output()
        .expect("run gecko-shell")
}

fn fixture() -> String {
    format!(
        "{}/../tests/fixtures/hello.html",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn temp_png(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("gecko-shell-{}-{name}.png", std::process::id()))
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
