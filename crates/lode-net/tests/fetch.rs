use std::sync::Arc;

use lode_net::file::{FileError, read_file};
use lode_net::{
    CancelToken, Destination, FetchError, FetchRequest, Fetcher, MockFetcher, Origin, Url,
};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[test]
fn mock_fetcher_serves_canned_responses_and_logs_calls() {
    let m = MockFetcher::new();
    m.respond(
        "https://a.test/",
        200,
        &[("Content-Type", "text/html")],
        b"<p>hi",
    )
    .respond("https://a.test/moved", 302, &[("Location", "/")], b"")
    .fail("https://a.test/down", FetchError::Network("refused".into()));
    let cancel = CancelToken::new();

    let mut req = FetchRequest::new(u("https://a.test/#frag"), Destination::Document);
    req.initiator = Some(Origin::opaque());
    req.referrer = Some(u("https://b.test/"));
    let mut resp = m.fetch(&req, &cancel).unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("text/html"));
    let body = resp
        .read_limited(
            100,
            std::time::Instant::now() + std::time::Duration::from_secs(5),
            &cancel,
        )
        .unwrap();
    assert_eq!(body, b"<p>hi");
    // The same URL can be fetched again.
    assert!(m.fetch(&req, &cancel).is_ok());

    let resp = m
        .fetch(
            &FetchRequest::new(u("https://a.test/moved"), Destination::Document),
            &cancel,
        )
        .unwrap();
    assert_eq!(resp.status, 302);
    assert_eq!(resp.header("LOCATION"), Some("/"));

    assert_eq!(
        m.fetch(
            &FetchRequest::new(u("https://a.test/down"), Destination::Image),
            &cancel
        )
        .unwrap_err(),
        FetchError::Network("refused".into())
    );
    assert!(matches!(
        m.fetch(
            &FetchRequest::new(u("https://a.test/nope"), Destination::Style),
            &cancel
        ),
        Err(FetchError::Network(_))
    ));

    let calls = m.calls();
    assert_eq!(calls.len(), 5);
    assert_eq!(calls[0], req);
    assert_eq!(calls[0].referrer, Some(u("https://b.test/")));
    assert_eq!(calls[3].destination, Destination::Image);
    assert_eq!(calls[4].url.as_str(), "https://a.test/nope");
}

#[test]
fn mock_fetcher_honours_cancellation() {
    let m = MockFetcher::new();
    m.respond("https://a.test/", 200, &[], b"x");
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(cancel.is_cancelled());
    assert_eq!(
        m.fetch(
            &FetchRequest::new(u("https://a.test/"), Destination::Document),
            &cancel
        )
        .unwrap_err(),
        FetchError::Cancelled
    );
    assert_eq!(m.calls().len(), 1, "the call is logged even when cancelled");
}

#[test]
fn mock_fetcher_is_a_shareable_trait_object() {
    let m: Arc<dyn Fetcher> = Arc::new(MockFetcher::new());
    let m2 = m.clone();
    let r = std::thread::spawn(move || {
        m2.fetch(
            &FetchRequest::new(u("https://a.test/"), Destination::Document),
            &CancelToken::new(),
        )
        .map(|_| ())
    })
    .join()
    .unwrap();
    assert!(r.is_err());
}

#[test]
fn cancel_tokens_share_state() {
    let a = CancelToken::new();
    let b = a.clone();
    assert!(!b.is_cancelled());
    a.cancel();
    assert!(b.is_cancelled());
    assert!(!CancelToken::new().is_cancelled());
}

#[test]
fn request_defaults() {
    let r = FetchRequest::new(u("https://a.test/"), Destination::Image);
    assert!(r.initiator.is_none() && r.referrer.is_none() && r.top_level_url.is_none());
    assert!(r.headers.is_empty());
    assert_eq!(
        FetchError::TooLarge { limit: 3 }.to_string(),
        "body larger than 3 bytes"
    );
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("lode-net-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn file_loader() {
    let dir = temp_dir("file");
    let file = dir.join("a.html");
    std::fs::write(&file, b"<p>hi").unwrap();
    let url = Url::from_file_path(&file).unwrap();

    assert_eq!(read_file(&url, 5).unwrap(), b"<p>hi");
    assert_eq!(read_file(&url, 4), Err(FileError::TooLarge { limit: 4 }));
    assert_eq!(read_file(&url, u64::MAX).unwrap(), b"<p>hi");

    let dir_url = Url::from_file_path(&dir).unwrap();
    assert_eq!(read_file(&dir_url, 100), Err(FileError::NotRegularFile));

    let missing = Url::from_file_path(dir.join("missing")).unwrap();
    assert!(matches!(read_file(&missing, 100), Err(FileError::Io(_))));

    assert_eq!(
        read_file(&u("https://a.test/x"), 100),
        Err(FileError::InvalidUrl)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
