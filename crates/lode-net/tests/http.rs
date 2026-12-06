//! `HttpFetcher` against local `TcpListener` servers. No test touches the network.
#![cfg(feature = "http-client")]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lode_net::redirect::{FetchLimits, HopDecision, PolicyContext, fetch_with_redirects};
use lode_net::{
    CancelToken, Destination, FetchError, FetchRequest, Fetcher, HttpFetcher, Initiator, Url,
};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

/// Reads one request head (up to the blank line) and returns it as text.
fn read_request(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&head).into_owned()
}

/// Serves `connections` connections with `handler`; returns the port, a channel with the request
/// heads seen, and the server thread.
fn serve<F>(connections: usize, handler: F) -> (u16, mpsc::Receiver<String>, JoinHandle<()>)
where
    F: Fn(&mut TcpStream) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        for _ in 0..connections {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let head = read_request(&mut stream);
            let _ = tx.send(head);
            handler(&mut stream);
        }
    });
    (port, rx, handle)
}

fn respond(stream: &mut TcpStream, status: &str, headers: &[(&str, String)], body: &[u8]) {
    let mut out = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (n, v) in headers {
        out.push_str(&format!("{n}: {v}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn fetch(url: &str) -> Result<lode_net::FetchResponse, FetchError> {
    HttpFetcher::new().fetch(
        &FetchRequest::new(u(url), Destination::Document),
        &CancelToken::new(),
    )
}

fn read_all(resp: &mut lode_net::FetchResponse, limit: u64) -> Result<Vec<u8>, FetchError> {
    resp.read_limited(limit, deadline(), &CancelToken::new())
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// A valid brotli stream made of one uncompressed meta-block (at most 65536 bytes).
fn brotli_stored(data: &[u8]) -> Vec<u8> {
    assert!(!data.is_empty() && data.len() <= 65536);
    // Bits, LSB first: WBITS=16 (0), ISLAST=0, MNIBBLES=4 (00), MLEN-1 (16 bits),
    // ISUNCOMPRESSED=1, then padding to the byte boundary.
    let header: u32 = ((data.len() as u32 - 1) << 4) | (1 << 20);
    let mut out = header.to_le_bytes()[..3].to_vec();
    out.extend_from_slice(data);
    out.push(0x03); // ISLAST=1, ISLASTEMPTY=1
    out
}

#[test]
fn serves_a_200_body_and_sends_the_expected_headers() {
    let (port, rx, server) = serve(1, |s| {
        respond(
            s,
            "200 OK",
            &[("Content-Type", "text/html".into())],
            b"<p>hi",
        );
    });
    let mut req = FetchRequest::new(
        u(&format!("http://127.0.0.1:{port}/p?q=1#frag")),
        Destination::Document,
    );
    req.headers.push(("Accept".into(), "text/html".into()));
    req.headers.push(("User-Agent".into(), "LodeTest/1".into()));
    req.headers.push(("Cookie".into(), "secret=1".into()));
    req.headers
        .push(("Authorization".into(), "Bearer x".into()));
    req.referrer = Some(u("https://ref.test/page"));
    let mut resp = HttpFetcher::new().fetch(&req, &CancelToken::new()).unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("text/html"));
    assert_eq!(read_all(&mut resp, 100).unwrap(), b"<p>hi");
    server.join().unwrap();

    let head = rx.recv().unwrap().to_ascii_lowercase();
    assert!(head.starts_with("get /p?q=1 http/1.1\r\n"), "{head}");
    assert!(head.contains("\r\naccept: text/html\r\n"), "{head}");
    assert!(head.contains("\r\nuser-agent: lodetest/1\r\n"), "{head}");
    assert!(
        head.contains("\r\nreferer: https://ref.test/page\r\n"),
        "{head}"
    );
    assert!(
        head.contains("accept-encoding: gzip, deflate, br"),
        "{head}"
    );
    assert!(!head.contains("cookie"), "{head}");
    assert!(!head.contains("authorization"), "{head}");
    assert!(!head.contains("frag"), "{head}");
}

#[test]
fn default_user_agent_is_not_ureqs() {
    let (port, rx, server) = serve(1, |s| respond(s, "200 OK", &[], b""));
    fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
    server.join().unwrap();
    let head = rx.recv().unwrap().to_ascii_lowercase();
    assert!(head.contains("user-agent: lodestone\r\n"), "{head}");
}

#[test]
fn url_credentials_are_not_sent() {
    let (port, rx, server) = serve(1, |s| respond(s, "200 OK", &[], b""));
    fetch(&format!("http://user:pw@127.0.0.1:{port}/")).unwrap();
    server.join().unwrap();
    let head = rx.recv().unwrap().to_ascii_lowercase();
    assert!(!head.contains("authorization"), "{head}");
}

#[test]
fn a_404_is_a_response_not_an_error() {
    let (port, _rx, server) = serve(1, |s| respond(s, "404 Not Found", &[], b"missing"));
    let mut resp = fetch(&format!("http://127.0.0.1:{port}/x")).unwrap();
    assert_eq!(resp.status, 404);
    assert_eq!(read_all(&mut resp, 100).unwrap(), b"missing");
    server.join().unwrap();
}

#[test]
fn a_302_goes_back_to_the_caller_unfollowed() {
    // One connection only: following the redirect would fail to connect.
    let (port, _rx, server) = serve(1, |s| {
        respond(
            s,
            "302 Found",
            &[("Location", "http://127.0.0.1:1/elsewhere".into())],
            b"",
        );
    });
    let resp = fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
    assert_eq!(resp.status, 302);
    assert_eq!(
        resp.header("location"),
        Some("http://127.0.0.1:1/elsewhere")
    );
    server.join().unwrap();
}

#[test]
fn the_driver_follows_redirects_over_real_sockets() {
    let (port, _rx, server) = serve(2, |s| {
        // Both connections get the same handler; the second path differs.
        respond(s, "200 OK", &[], b"done");
    });
    // First hop is answered by a second server that redirects to the first.
    let (port2, _rx2, server2) = serve(1, move |s| {
        respond(
            s,
            "302 Found",
            &[("Location", format!("http://127.0.0.1:{port}/final"))],
            b"",
        );
    });
    let fetcher = HttpFetcher::new();
    let mut fin = fetch_with_redirects(
        &fetcher,
        FetchRequest::new(
            u(&format!("http://127.0.0.1:{port2}/start")),
            Destination::Document,
        ),
        PolicyContext::new(Initiator::Embedder),
        &mut |_: &lode_net::redirect::RedirectHop<'_>| HopDecision::Follow,
        &FetchLimits::new(100, CancelToken::new()),
    )
    .unwrap();
    assert_eq!(fin.url, u(&format!("http://127.0.0.1:{port}/final")));
    assert_eq!(fin.read_body().unwrap(), b"done");
    server2.join().unwrap();
    // The first server only served one request; unblock its second accept.
    let _ = TcpStream::connect(("127.0.0.1", port));
    server.join().unwrap();
}

#[test]
fn gzip_bodies_are_decoded() {
    let text = "hello gzip ".repeat(100);
    let body = gzip(text.as_bytes());
    let (port, _rx, server) = serve(1, move |s| {
        respond(s, "200 OK", &[("Content-Encoding", "gzip".into())], &body);
    });
    let mut resp = fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
    assert_eq!(resp.header("content-encoding"), None);
    assert_eq!(resp.header("content-length"), None);
    assert_eq!(read_all(&mut resp, 10_000).unwrap(), text.as_bytes());
    server.join().unwrap();
}

#[test]
fn brotli_bodies_are_decoded() {
    let text = "hello brotli ".repeat(50);
    let body = brotli_stored(text.as_bytes());
    let (port, _rx, server) = serve(1, move |s| {
        respond(s, "200 OK", &[("Content-Encoding", "br".into())], &body);
    });
    let mut resp = fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
    assert_eq!(read_all(&mut resp, 10_000).unwrap(), text.as_bytes());
    server.join().unwrap();
}

#[test]
fn deflate_bodies_are_decoded_zlib_and_raw() {
    let text = "hello deflate ".repeat(50);
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    zlib.write_all(text.as_bytes()).unwrap();
    let zlib = zlib.finish().unwrap();
    let mut raw = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    raw.write_all(text.as_bytes()).unwrap();
    let raw = raw.finish().unwrap();
    for body in [zlib, raw] {
        let (port, _rx, server) = serve(1, move |s| {
            respond(
                s,
                "200 OK",
                &[("Content-Encoding", "deflate".into())],
                &body,
            );
        });
        let mut resp = fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
        assert_eq!(read_all(&mut resp, 10_000).unwrap(), text.as_bytes());
        server.join().unwrap();
    }
}

#[test]
fn stacked_encodings_are_decoded_in_reverse_order() {
    let text = "layered ".repeat(40);
    let body = brotli_stored(&gzip(text.as_bytes()));
    let (port, _rx, server) = serve(1, move |s| {
        respond(
            s,
            "200 OK",
            &[("Content-Encoding", "gzip, br".into())],
            &body,
        );
    });
    let mut resp = fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
    assert_eq!(read_all(&mut resp, 10_000).unwrap(), text.as_bytes());
    server.join().unwrap();
}

#[test]
fn unknown_content_encoding_is_an_error() {
    let (port, _rx, server) = serve(1, |s| {
        respond(s, "200 OK", &[("Content-Encoding", "zstd".into())], b"x");
    });
    let err = fetch(&format!("http://127.0.0.1:{port}/")).unwrap_err();
    assert!(matches!(err, FetchError::Network(_)), "{err:?}");
    server.join().unwrap();
}

#[test]
fn a_corrupt_gzip_body_is_an_error() {
    let (port, _rx, server) = serve(1, |s| {
        respond(
            s,
            "200 OK",
            &[("Content-Encoding", "gzip".into())],
            b"not gzip at all",
        );
    });
    let mut resp = fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
    assert!(matches!(read_all(&mut resp, 1000), Err(FetchError::Io(_))));
    server.join().unwrap();
}

#[test]
fn a_gzip_bomb_hits_the_decoded_size_limit() {
    // 64 MiB of zeros compress to about 64 KiB; the limit counts decoded bytes.
    let bomb = gzip(&vec![0u8; 64 * 1024 * 1024]);
    assert!(bomb.len() < 1024 * 1024);
    let (port, _rx, server) = serve(1, move |s| {
        respond(s, "200 OK", &[("Content-Encoding", "gzip".into())], &bomb);
    });
    let mut resp = fetch(&format!("http://127.0.0.1:{port}/")).unwrap();
    let err = read_all(&mut resp, 1024 * 1024).unwrap_err();
    assert_eq!(err, FetchError::TooLarge { limit: 1024 * 1024 });
    server.join().unwrap();
}

#[test]
fn a_slow_body_can_be_cancelled() {
    // Headers at once, then one byte every 20 ms for much longer than the test runs.
    let (port, _rx, server) = serve(1, |s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n");
        for _ in 0..500 {
            if s.write_all(b"x").is_err() || s.flush().is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    });
    let cancel = CancelToken::new();
    let fetcher = HttpFetcher::new();
    let mut resp = fetcher
        .fetch(
            &FetchRequest::new(
                u(&format!("http://127.0.0.1:{port}/")),
                Destination::Document,
            ),
            &cancel,
        )
        .unwrap();
    let canceller = {
        let cancel = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            cancel.cancel();
        })
    };
    let started = Instant::now();
    let err = resp
        .read_limited(
            1024 * 1024,
            Instant::now() + Duration::from_secs(60),
            &cancel,
        )
        .unwrap_err();
    assert_eq!(err, FetchError::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(10));
    canceller.join().unwrap();
    drop(resp);
    server.join().unwrap();
}

#[test]
fn a_cancelled_token_fails_before_connecting() {
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = HttpFetcher::new()
        .fetch(
            &FetchRequest::new(u("http://127.0.0.1:9/"), Destination::Document),
            &cancel,
        )
        .unwrap_err();
    assert_eq!(err, FetchError::Cancelled);
}

#[test]
fn connection_refused_is_a_network_error() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let err = fetch(&format!("http://127.0.0.1:{port}/")).unwrap_err();
    assert!(matches!(err, FetchError::Network(_)), "{err:?}");
}

#[test]
fn non_http_schemes_are_refused_by_the_fetcher() {
    let err = fetch("file:///etc/passwd").unwrap_err();
    assert!(matches!(err, FetchError::Network(_)), "{err:?}");
}

#[test]
fn https_to_a_plain_http_listener_fails() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        // Read the TLS ClientHello, answer with plain HTTP and hang up.
        let mut buf = [0u8; 1024];
        let _ = tcp.read(&mut buf);
        let _ = tcp.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nplain");
    });
    let err = fetch(&format!("https://127.0.0.1:{port}/")).unwrap_err();
    assert!(matches!(err, FetchError::Network(_)), "{err:?}");
    server.join().unwrap();
}

/// A TLS server with a self-signed certificate for 127.0.0.1 (test fixtures in `tests/data`,
/// generated with openssl, never trusted by anything). Verification must fail: there is no way
/// to turn it off.
#[test]
fn a_self_signed_certificate_fails_verification() {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};

    let cert = CertificateDer::from(include_bytes!("data/selfsigned_cert.der").to_vec());
    let key = PrivateKeyDer::try_from(include_bytes!("data/selfsigned_key.der").to_vec()).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (served_tx, served_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let Ok((mut tcp, _)) = listener.accept() else {
            return;
        };
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
        let mut conn = rustls::ServerConnection::new(config).unwrap();
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        let mut buf = [0u8; 1024];
        // The client aborts the handshake with an alert, so this read fails.
        let read = tls.read(&mut buf);
        let _ = served_tx.send(read.map(|n| n > 0).unwrap_or(false));
    });
    let err = fetch(&format!("https://127.0.0.1:{port}/")).unwrap_err();
    assert!(matches!(err, FetchError::Network(_)), "{err:?}");
    // Valid for 127.0.0.1 and not a CA, so the only fault is that nobody trusts the issuer.
    assert!(err.to_string().contains("UnknownIssuer"), "{err}");
    // The server never received an HTTP request.
    assert_eq!(served_rx.recv_timeout(Duration::from_secs(15)), Ok(false));
    server.join().unwrap();
}
